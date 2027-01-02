use crate::{RestartPolicy, Run, RunOwner, run_index};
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
    pub secret_definition: Option<crate::secret_input::SecretDefinition>,
    #[serde(default)]
    pub windows: Option<crate::windows::WindowsDefinition>,
    #[serde(default)]
    pub schedule: Option<crate::schedule_model::ScheduleClaim>,
    pub restart: RestartPolicy,
    pub start_limit: Option<crate::StartLimit>,
    pub worktree: Option<String>,
    pub start_limit_notified: bool,
}

/// The row key is authoritative. A damaged body must not borrow another
/// owner's definitions, schedule or unit. Do not include JSON in diagnostics.
pub(crate) fn decode(
    tx: &Transaction<'_>,
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Option<StoredRun>> {
    let id: String = row.get("id")?;
    let Ok(text) = row.get::<_, String>("body") else {
        unreadable(&id);
        return Ok(None);
    };
    let Ok(mut stored) = serde_json::from_str::<StoredRun>(&text) else {
        unreadable(&id);
        return Ok(None);
    };
    let project: Option<String> = row.get("project_id")?;
    let owner: String = row.get("owner")?;
    if stored.run.id != id
        || stored.run.project_id != project
        || owner != RunOwner::of(project.as_deref()).key()
    {
        unreadable(&id);
        return Ok(None);
    }
    if let Some(claim) = &stored.schedule {
        let linked: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM runtime_schedule_claims
             WHERE owner=?1 AND schedule_id=?2 AND at_ms=?3 AND task=?4 AND run_id=?5)",
            params![owner, claim.schedule_id, claim.at, claim.task, id],
            |r| r.get(0),
        )?;
        if !linked
            || claim.project_id != project
            || claim.task != stored.run.def_id
            || stored.run.kind != crate::RunKind::Scheduled
        {
            unreadable(&id);
            return Ok(None);
        }
    }
    if stored.run.kind == crate::RunKind::AgentTest && stored.run.agent_id.is_none() {
        stored.run.agent_id = stored.worktree.clone();
    }
    Ok(Some(stored))
}
pub(crate) fn get(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<StoredRun>> {
    tx.query_row(
        "SELECT body,id,owner,project_id FROM runtime_runs WHERE id=?1",
        [id],
        |r| decode(tx, r),
    )
    .optional()
    .map(Option::flatten)
}
pub(crate) fn put(tx: &Transaction<'_>, value: &StoredRun) -> rusqlite::Result<()> {
    let body = serde_json::to_string(value)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let owner = RunOwner::of(value.run.project_id.as_deref());
    if value.schedule.as_ref().is_some_and(|c| {
        c.project_id != value.run.project_id
            || c.task != value.run.def_id
            || value.run.kind != crate::RunKind::Scheduled
    }) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let written=tx.execute(
        "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(id) DO UPDATE SET started_ms=excluded.started_ms,body=excluded.body WHERE runtime_runs.owner=excluded.owner AND runtime_runs.project_id IS excluded.project_id",
        params![
            value.run.id,
            owner.key(),
            owner.project_id(),
            value.run.started_ms,
            body
        ],
    )?;
    if written != 1 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(())
}

fn unreadable(id: &str) {
    tracing::warn!(run_id = id, unreadable = 1, "unreadable run record skipped");
}

pub(crate) fn problem_history(
    tx: &Transaction<'_>,
    owner: &RunOwner,
) -> rusqlite::Result<Vec<StoredRun>> {
    tx.prepare(run_index::PROBLEM_HISTORY)?
        .query_map([owner.key()], |row| decode(tx, row))?
        .filter_map(Result::transpose)
        .take(129)
        .collect()
}

/// One snapshot so a run finishing during a refresh cannot fall between
/// the history and live queries. Keep unit identity checks from live_unit_runs.
pub(crate) fn problem_page(
    tx: &Transaction<'_>,
    owner: &RunOwner,
    paths: &devbox_core::Paths,
) -> rusqlite::Result<(Vec<StoredRun>, bool)> {
    let mut runs = problem_history(tx, owner)?;
    let truncated = runs.len() > 128;
    runs.truncate(128);
    let mut live = tx.prepare_cached(run_index::PROBLEM_LIVE)?;
    for row in live
        .query_map([owner.key()], |row| decode(tx, row))?
        .filter_map(Result::transpose)
    {
        let stored = row?;
        let run = &stored.run;
        if crate::exit_record::validate_identity(&run.id).is_err()
            || crate::launch::unit_name(&run.id, paths) != run.unit
        {
            tracing::warn!(run_id = %run.id, "mismatched run unit skipped");
            continue;
        }
        runs.push(stored);
    }
    Ok((runs, truncated))
}

/// Live service runs of the whole owner, or of one definition identity
/// (worktree, definition id), ready first, then newest.
/// `IS` also matches the NULL worktree of a start that named none.
pub(crate) fn live_services(
    tx: &Transaction<'_>,
    owner: &RunOwner,
    identity: Option<(Option<&str>, &str)>,
) -> rusqlite::Result<Vec<StoredRun>> {
    let (worktree, definition) = identity.unzip();
    tx.prepare(run_index::LIVE_SERVICES)?
        .query_map(params![owner.key(), definition, worktree.flatten()], |r| {
            decode(tx, r)
        })?
        .filter_map(Result::transpose)
        .collect()
}

/// Prefer a live invocation; history volume cannot evict a running service.
pub(crate) fn representative(
    tx: &Transaction<'_>,
    owner: &RunOwner,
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
    owner: &RunOwner,
    definition: &str,
) -> rusqlite::Result<Option<StoredRun>> {
    find(tx, run_index::REPRESENTATIVE_NEWEST, owner, definition)
}

fn find(
    tx: &Transaction<'_>,
    query: &str,
    owner: &RunOwner,
    definition: &str,
) -> rusqlite::Result<Option<StoredRun>> {
    tx.prepare_cached(query)?
        .query_map(params![owner.key(), definition], |row| decode(tx, row))?
        .find_map(Result::transpose)
        .transpose()
}

/// Every live run of every project, newest first.
pub(crate) fn live_runs(tx: &Transaction<'_>) -> rusqlite::Result<Vec<StoredRun>> {
    tx.prepare(run_index::LIVE_RUNS)?
        .query_map([], |row| decode(tx, row))?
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

/// Only commands need the independent lost-notice path. Long-lived services
/// already have a probe with restart and readiness semantics of its own.
pub(crate) fn live_command_ids(tx: &Transaction<'_>) -> rusqlite::Result<Vec<String>> {
    tx.prepare_cached(
        "SELECT id FROM runtime_runs INDEXED BY runtime_runs_live
         WHERE live=1 AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.kind')!='service'
         ORDER BY started_ms DESC,id",
    )?.query_map([], |row| row.get(0))?.collect()
}

pub(crate) fn has_any(tx: &Transaction<'_>) -> rusqlite::Result<bool> {
    tx.query_row("SELECT EXISTS(SELECT 1 FROM runtime_runs)", [], |row| {
        row.get(0)
    })
}

/// Startup reconciliation targets: live runs, or any stored run whose systemd unit is still loaded.
pub(crate) fn reconcile_candidate_ids(
    tx: &Transaction<'_>,
    instance: &str,
    loaded_units: &std::collections::HashSet<String>,
) -> rusqlite::Result<Vec<String>> {
    // Read the live partial index, then seek only the named, completed
    // rows. A loaded live unit is already in the first set.
    let mut stmt = tx.prepare_cached(run_index::RECONCILE_LIVE)?;
    let mut rows = stmt.query([])?;
    let mut ids = Vec::new();
    let mut add = |row: &rusqlite::Row<'_>, expected: Option<&str>| -> rusqlite::Result<()> {
        if let Some(value) = decode(tx, row)?
            && expected.is_none_or(|unit| unit == value.run.unit)
        {
            // The old table is not STRICT. A damaged sorting column
            // must not prevent unrelated runs and schedules from starting.
            let started: i64 = row
                .get("started_ms")
                .unwrap_or_else(|_| i64::try_from(value.run.started_ms).unwrap_or(i64::MAX));
            ids.push((std::cmp::Reverse(started), value.run.id));
        }
        Ok(())
    };
    while let Some(row) = rows.next()? {
        add(row, None)?;
    }
    let prefix = format!("devbox-{instance}-run-");
    let mut lookup = tx.prepare_cached(run_index::RECONCILE_LOADED)?;
    for unit in loaded_units {
        let Some(id) = unit
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(".service"))
        else {
            continue;
        };
        if crate::exit_record::validate_identity(id).is_ok() {
            lookup
                .query_row([id], |row| add(row, Some(unit)))
                .optional()?;
        }
    }
    ids.sort_unstable();
    Ok(ids.into_iter().map(|(_, id)| id).collect())
}
