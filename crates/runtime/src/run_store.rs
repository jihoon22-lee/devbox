use crate::{RestartPolicy, Run};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

pub const MIGRATION_2: &str = "
CREATE TABLE runtime_runs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects_projects(id) ON DELETE CASCADE,
    started_ms INTEGER NOT NULL,
    body TEXT NOT NULL
);
CREATE INDEX runtime_runs_project ON runtime_runs(project_id, started_ms DESC);
";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredRun {
    #[serde(default)]
    pub source_cwd: Option<String>,
    pub run: Run,
    #[serde(default)]
    pub secret_definition: Option<crate::RunDef>,
    #[serde(default)]
    pub windows: Option<crate::windows::WindowsDefinition>,
    #[serde(default)]
    pub schedule: Option<crate::schedule_model::ScheduleClaim>,
    pub restart: RestartPolicy,
    pub start_limit: Option<crate::StartLimit>,
    pub worktree: Option<String>,
    pub start_limit_notified: bool,
}

fn decode(text: String) -> rusqlite::Result<StoredRun> {
    let mut stored: StoredRun = serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;
    if stored.run.kind == crate::RunKind::AgentTest && stored.run.agent_id.is_none() {
        stored.run.agent_id = stored.worktree.clone();
    }
    Ok(stored)
}
pub(crate) fn get(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<StoredRun>> {
    tx.query_row("SELECT body FROM runtime_runs WHERE id=?1", [id], |r| {
        decode(r.get(0)?)
    })
    .optional()
}
pub(crate) fn list(
    tx: &Transaction<'_>,
    project: Option<&str>,
    agent_id: Option<&str>,
    limit: u32,
) -> rusqlite::Result<Vec<StoredRun>> {
    // The badge asks for one agent in one project. An optional-OR predicate forces
    // SQLite to scan and sort every project instead of using runtime_runs_project.
    let scope = if project.is_some() {
        "project_id=?1"
    } else {
        "?1 IS NULL"
    };
    let query = format!(
        "SELECT body FROM runtime_runs \
         WHERE {scope} \
           AND (?2 IS NULL OR (json_extract(body,'$.run.kind')='agentTest' AND COALESCE(json_extract(body,'$.run.agentId'), json_extract(body,'$.worktree'))=?2)) \
         ORDER BY started_ms DESC,id LIMIT ?3"
    );
    tx.prepare(&query)?
        .query_map(params![project, agent_id, limit], |r| decode(r.get(0)?))?
        .collect()
}
pub(crate) fn put(tx: &Transaction<'_>, value: &StoredRun) -> rusqlite::Result<()> {
    let body = serde_json::to_string(value)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    tx.execute(
        "INSERT INTO runtime_runs(id,project_id,started_ms,body) VALUES(?1,?2,?3,?4)
        ON CONFLICT(id) DO UPDATE SET started_ms=excluded.started_ms,body=excluded.body",
        params![
            value.run.id,
            value.run.project_id,
            value.run.started_ms,
            body
        ],
    )?;
    Ok(())
}

pub(crate) fn problem_history(
    tx: &Transaction<'_>,
    project: &str,
) -> rusqlite::Result<Vec<StoredRun>> {
    tx.prepare("SELECT body FROM runtime_runs WHERE project_id=?1 AND json_extract(body,'$.run.state') NOT IN ('starting','running','restarting') ORDER BY started_ms DESC,id LIMIT 129")?
        .query_map([project],|r|decode(r.get(0)?))?.collect()
}

/// Live service runs of the whole project, or of one definition identity
/// (worktree, definition id), ready first, then newest.
/// `IS` also matches the NULL worktree of a start that named none.
pub(crate) fn live_services(
    tx: &Transaction<'_>,
    project: &str,
    identity: Option<(Option<&str>, &str)>,
) -> rusqlite::Result<Vec<StoredRun>> {
    let (worktree, definition) = identity.unzip();
    tx.prepare("SELECT body FROM runtime_runs WHERE project_id=?1 AND (?2 IS NULL OR (json_extract(body,'$.run.defId')=?2 AND json_extract(body,'$.worktree') IS ?3)) AND json_extract(body,'$.run.kind')='service' AND json_extract(body,'$.run.state') IN ('starting','running','restarting') ORDER BY json_extract(body,'$.run.ready') DESC,started_ms DESC,id")?
        .query_map(params![project, definition, worktree.flatten()], |r| decode(r.get(0)?))?
        .collect()
}

/// Prefer a live invocation; history volume cannot evict a running service.
pub(crate) fn representative(
    tx: &Transaction<'_>,
    project: &str,
    definition: &str,
) -> rusqlite::Result<Option<StoredRun>> {
    tx.query_row("SELECT body FROM runtime_runs WHERE project_id=?1 AND json_extract(body,'$.run.defId')=?2 AND json_extract(body,'$.run.kind')!='agentTest' ORDER BY (json_extract(body,'$.run.state') IN ('starting','running','restarting')) DESC,started_ms DESC,id LIMIT 1",
        params![project, definition], |row| decode(row.get(0)?)).optional()
}

pub(crate) fn has_live_services(tx: &Transaction<'_>) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM runtime_runs WHERE json_extract(body,'$.run.kind')='service' AND json_extract(body,'$.run.state') IN ('starting','running','restarting'))",
        [],
        |row| row.get(0),
    )
}

pub(crate) fn live_service_ids(tx: &Transaction<'_>) -> rusqlite::Result<Vec<String>> {
    tx.prepare(
        "SELECT id FROM runtime_runs WHERE json_extract(body,'$.run.kind')='service' AND json_extract(body,'$.run.state') IN ('starting','running','restarting') ORDER BY started_ms DESC,id",
    )?
    .query_map([], |row| row.get(0))?
    .collect()
}

pub(crate) fn has_any(tx: &Transaction<'_>) -> rusqlite::Result<bool> {
    tx.query_row("SELECT EXISTS(SELECT 1 FROM runtime_runs)", [], |row| {
        row.get(0)
    })
}

/// Startup reconciliation targets: live runs, or any stored run whose systemd unit is still loaded.
pub(crate) fn reconcile_candidate_ids(
    tx: &Transaction<'_>,
    loaded_units: &std::collections::HashSet<String>,
) -> rusqlite::Result<Vec<String>> {
    let mut stmt = tx.prepare(
        "SELECT id, json_extract(body,'$.run.state'), json_extract(body,'$.run.unit') FROM runtime_runs ORDER BY started_ms DESC,id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut ids = Vec::new();
    for row in rows {
        let (id, state, unit) = row?;
        let live = matches!(
            state.as_deref(),
            Some("starting" | "running" | "restarting")
        );
        if live || unit.as_deref().is_some_and(|u| loaded_units.contains(u)) {
            ids.push(id);
        }
    }
    Ok(ids)
}
