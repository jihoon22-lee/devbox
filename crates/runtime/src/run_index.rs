//! Schema 6 and the run queries that depend on its indexes.
use crate::{RunOwner, run_store};
use rusqlite::{ToSql, Transaction};
use sha2::{Digest, Sha256};

/// The two columns computed from the body, so writers stay unchanged. A broken body must
/// not fail a migration: it has no definition and is not live. Schema 7 declares them again.
macro_rules! def_id_column {
    () => {
        "def_id TEXT GENERATED ALWAYS AS
   (CASE WHEN json_valid(body) THEN json_extract(body,'$.run.defId') END) VIRTUAL"
    };
}
macro_rules! live_column {
    () => {
        "live INTEGER GENERATED ALWAYS AS
   (CASE WHEN json_valid(body) THEN json_extract(body,'$.run.state') IN ('starting','running','restarting') ELSE 0 END) VIRTUAL"
    };
}
pub(crate) use {def_id_column, live_column};

pub const MIGRATION_6: &str = concat!(
    "
ALTER TABLE runtime_runs ADD COLUMN ",
    def_id_column!(),
    ";
ALTER TABLE runtime_runs ADD COLUMN ",
    live_column!(),
    ";
CREATE INDEX runtime_runs_started ON runtime_runs(started_ms DESC, id);
CREATE INDEX runtime_runs_definition ON runtime_runs(project_id, def_id, started_ms DESC, id);
CREATE INDEX runtime_runs_live ON runtime_runs(started_ms DESC, id) WHERE live=1;
"
);

// `live=1` stays a literal: SQLite uses a partial index only when the text of the
// query implies its condition. With a project condition the index is also named,
// or SQLite reads every run of that project through an index that starts with it.
pub(crate) const PROBLEM_HISTORY: &str = "SELECT id,body,owner,project_id FROM runtime_runs WHERE owner=?1 AND live=0 ORDER BY started_ms DESC,id";
pub(crate) const PROBLEM_LIVE: &str = "SELECT id,body,owner,project_id FROM runtime_runs INDEXED BY runtime_runs_live WHERE live=1 AND owner=?1 ORDER BY started_ms DESC,id";
pub(crate) const LIVE_SERVICES: &str = "SELECT id,body,owner,project_id FROM runtime_runs INDEXED BY runtime_runs_live WHERE live=1 AND owner=?1 AND (?2 IS NULL OR (def_id=?2 AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.worktree') IS ?3)) AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.kind')='service' ORDER BY json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.ready') DESC,started_ms DESC,id";
pub(crate) const REPRESENTATIVE_LIVE: &str = "SELECT id,body,owner,project_id FROM runtime_runs INDEXED BY runtime_runs_live WHERE live=1 AND owner=?1 AND def_id=?2 AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.kind')!='agentTest' ORDER BY started_ms DESC,id";
pub(crate) const REPRESENTATIVE_NEWEST: &str = "SELECT id,body,owner,project_id FROM runtime_runs WHERE owner=?1 AND def_id=?2 AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.kind')!='agentTest' ORDER BY started_ms DESC,id";
pub(crate) const HAS_LIVE_SERVICES: &str = "SELECT EXISTS(SELECT 1 FROM runtime_runs WHERE live=1 AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.kind')='service')";
pub(crate) const LIVE_SERVICE_IDS: &str = "SELECT id FROM runtime_runs WHERE live=1 AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.kind')='service' ORDER BY started_ms DESC,id";
pub(crate) const LIVE_RUNS: &str =
    "SELECT id,body,owner,project_id FROM runtime_runs WHERE live=1 ORDER BY started_ms DESC,id";
pub(crate) const RECONCILE_LIVE: &str = "SELECT id,body,owner,project_id,started_ms FROM runtime_runs INDEXED BY runtime_runs_live WHERE live=1 ORDER BY started_ms DESC,id";
pub(crate) const RECONCILE_LOADED: &str =
    "SELECT id,body,owner,project_id,started_ms FROM runtime_runs WHERE id=?1 AND live=0";
// Ordering by id would make SQLite walk the whole table in primary key order.
pub(crate) const LIVE_UNIT_RUNS: &str = "SELECT json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.unit'),id,project_id,json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.defId') FROM runtime_runs WHERE live=1 AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.id')=id AND json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.projectId') IS project_id ORDER BY started_ms DESC,id";
pub(crate) const SUMMARY: &str = "SELECT count(*),count(CASE WHEN json_extract(CASE WHEN json_valid(body) THEN body END,'$.run.kind')='service' THEN 1 END) FROM runtime_runs WHERE live=1";

#[derive(Clone, Copy)]
pub(crate) struct Filters<'a> {
    pub owner: Option<&'a RunOwner>,
    pub agent: Option<&'a str>,
    pub definition: Option<&'a str>,
}

impl Filters<'_> {
    /// What a cursor carries so that it cannot continue another list.
    pub(crate) fn key(&self) -> String {
        let values =
            serde_json::json!([self.owner.map(RunOwner::key), self.agent, self.definition])
                .to_string();
        let mut key = format!("{:x}", Sha256::digest(values.as_bytes()));
        key.truncate(16);
        key
    }
}

/// The conditions an index can use are written only when in use: an optional-OR
/// form of them would keep SQLite from seeking. The others are always there.
pub(crate) fn list_sql(
    project: bool,
    definition: bool,
    after: bool,
    projects_only: bool,
) -> String {
    let compatibility = if projects_only {
        " AND project_id IS NOT NULL"
    } else {
        ""
    };
    let project = if project {
        "owner=:owner"
    } else {
        ":owner IS NULL"
    };
    let definition = if definition {
        " AND def_id=:definition"
    } else {
        ""
    };
    let after = if after {
        " AND started_ms<=:started AND (started_ms<:started OR id>:id)"
    } else {
        ""
    };
    format!(
        "SELECT started_ms,id,body,owner,project_id FROM runtime_runs \
         WHERE {project}{definition}{after}{compatibility} \
           AND (:agent IS NULL OR CASE WHEN json_valid(body) THEN json_extract(body,'$.run.kind')='agentTest' AND COALESCE(json_extract(body,'$.run.agentId'), json_extract(body,'$.worktree'))=:agent ELSE 1 END) \
         ORDER BY started_ms DESC,id LIMIT :limit"
    )
}

type Page = (Vec<crate::Run>, Option<(i64, String)>);

/// Keyset seeks pass corrupt records without charging them against the page.
/// Stay in one snapshot, decoding at most 1024 bodies. Only step over the
/// lookahead row to check for more history, without decoding or logging it.
pub(crate) fn page(
    tx: &Transaction<'_>,
    filters: Filters<'_>,
    mut position: Option<(i64, String)>,
    limit: u32,
    paged: bool,
    projects_only: bool,
) -> rusqlite::Result<Option<Page>> {
    const BATCH: u32 = 64;
    let read = BATCH + 1;
    let owner = filters.owner.map(RunOwner::key);
    let mut items = Vec::new();
    for _ in 0..(1024 / BATCH) {
        let after = position.as_ref().map(|(at, id)| (*at, id.as_str()));
        let query = list_sql(
            filters.owner.is_some(),
            filters.definition.is_some(),
            after.is_some(),
            projects_only,
        );
        let mut params: Vec<(&str, &dyn ToSql)> = vec![
            (":owner", &owner),
            (":agent", &filters.agent),
            (":limit", &read),
        ];
        if let Some(definition) = &filters.definition {
            params.push((":definition", definition));
        }
        if let Some((started, id)) = &after {
            params.push((":started", started));
            params.push((":id", id));
        }
        let mut statement = tx.prepare_cached(&query)?;
        let mut rows = statement.query(params.as_slice())?;
        for _ in 0..BATCH {
            let Some(row) = rows.next()? else {
                return Ok(Some((items, None)));
            };
            position = Some((row.get(0)?, row.get(1)?));
            items.extend(run_store::decode(tx, row)?.map(|stored| stored.run));
            if items.len() == limit as usize {
                let more = paged && rows.next()?.is_some();
                return Ok(Some((items, if more { position } else { None })));
            }
        }
        if rows.next()?.is_none() {
            return Ok(Some((items, None)));
        }
    }
    Ok(None)
}
