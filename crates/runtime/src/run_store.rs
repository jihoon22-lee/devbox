use crate::{
    RestartPolicy, Run,
    owner_schema::{project_of, project_owner},
    run_index,
};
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

pub(crate) fn decode(text: String) -> rusqlite::Result<StoredRun> {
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
pub(crate) fn put(tx: &Transaction<'_>, value: &StoredRun) -> rusqlite::Result<()> {
    let body = serde_json::to_string(value)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let owner = project_owner(&value.run.project_id);
    tx.execute(
        "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(id) DO UPDATE SET started_ms=excluded.started_ms,body=excluded.body",
        params![
            value.run.id,
            owner,
            project_of(&owner),
            value.run.started_ms,
            body
        ],
    )?;
    Ok(())
}

/// Isolate a bad body from its neighbours. Never log a decode error: it may quote the body.
pub(crate) fn readable(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<StoredRun>> {
    let id: String = row.get("id")?;
    let run = row
        .get("body")
        .and_then(decode)
        .ok()
        .filter(|s| s.run.id == id);
    if run.is_none() {
        unreadable(&id);
    }
    Ok(run)
}
fn unreadable(id: &str) {
    tracing::warn!(run_id = id, unreadable = 1, "unreadable run record skipped");
}

pub(crate) fn problem_history(
    tx: &Transaction<'_>,
    owner: &str,
) -> rusqlite::Result<Vec<StoredRun>> {
    tx.prepare(
        "SELECT id,body FROM runtime_runs WHERE owner=?1 AND live=0 ORDER BY started_ms DESC,id",
    )?
    .query_map([owner],readable)?
    .filter_map(Result::transpose)
    .take(129)
    .collect()
}

/// Live service runs of the whole owner, or of one definition identity
/// (worktree, definition id), ready first, then newest.
/// `IS` also matches the NULL worktree of a start that named none.
pub(crate) fn live_services(
    tx: &Transaction<'_>,
    owner: &str,
    identity: Option<(Option<&str>, &str)>,
) -> rusqlite::Result<Vec<StoredRun>> {
    let (worktree, definition) = identity.unzip();
    tx.prepare(run_index::LIVE_SERVICES)?
        .query_map(params![owner, definition, worktree.flatten()], readable)?
        .filter_map(Result::transpose)
        .collect()
}

/// Prefer a live invocation; history volume cannot evict a running service.
pub(crate) fn representative(
    tx: &Transaction<'_>,
    owner: &str,
    definition: &str,
) -> rusqlite::Result<Option<StoredRun>> {
    match find(tx, run_index::REPRESENTATIVE_LIVE, owner, definition)? {
        Some(run) => Ok(Some(run)),
        None => newest(tx, owner, definition),
    }
}

/// The newest run of one definition, live or not.
pub(crate) fn newest(
    tx: &Transaction<'_>,
    owner: &str,
    definition: &str,
) -> rusqlite::Result<Option<StoredRun>> {
    find(tx, run_index::REPRESENTATIVE_NEWEST, owner, definition)
}

fn find(
    tx: &Transaction<'_>,
    query: &str,
    owner: &str,
    definition: &str,
) -> rusqlite::Result<Option<StoredRun>> {
    tx.prepare_cached(query)?
        .query_map(params![owner, definition], readable)?
        .find_map(Result::transpose)
        .transpose()
}

/// Every live run of every project, newest first.
pub(crate) fn live_runs(tx: &Transaction<'_>) -> rusqlite::Result<Vec<StoredRun>> {
    tx.prepare(run_index::LIVE_RUNS)?
        .query_map([], readable)?
        .filter_map(Result::transpose)
        .collect()
}

pub(crate) fn has_live_services(tx: &Transaction<'_>) -> rusqlite::Result<bool> {
    tx.query_row(run_index::HAS_LIVE_SERVICES, [], |row| row.get(0))
}

pub(crate) fn live_service_ids(tx: &Transaction<'_>) -> rusqlite::Result<Vec<String>> {
    tx.prepare(run_index::LIVE_SERVICE_IDS)?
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
        "SELECT id,live,CASE WHEN json_valid(body) THEN json_extract(body,'$.run.unit') END FROM runtime_runs ORDER BY started_ms DESC,id",
    )?;
    let mut rows = stmt.query([])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let (Ok(live), Ok(unit)) = (row.get::<_, bool>(1), row.get::<_, String>(2)) else {
            unreadable(&id);
            continue;
        };
        if live || loaded_units.contains(&unit) {
            // Decode candidates only, not the entire history. A structurally
            // incomplete JSON object must not reach reconcile_one either.
            if tx
                .query_row(
                    "SELECT id,body FROM runtime_runs WHERE id=?1",
                    [&id],
                    readable,
                )?
                .is_some()
            {
                ids.push(id);
            }
        }
    }
    Ok(ids)
}
