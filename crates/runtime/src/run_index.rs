//! Schema 6 and the run queries that depend on its indexes.
use crate::run_store::{self, StoredRun};
use rusqlite::{ToSql, Transaction};
use sha2::{Digest, Sha256};

/// Both columns are computed from the body, so writers stay unchanged. A broken
/// body must not fail the migration: it has no definition and is not live.
pub const MIGRATION_6: &str = "
ALTER TABLE runtime_runs ADD COLUMN def_id TEXT GENERATED ALWAYS AS
   (CASE WHEN json_valid(body) THEN json_extract(body,'$.run.defId') END) VIRTUAL;
ALTER TABLE runtime_runs ADD COLUMN live INTEGER GENERATED ALWAYS AS
   (CASE WHEN json_valid(body) THEN json_extract(body,'$.run.state') IN ('starting','running','restarting') ELSE 0 END) VIRTUAL;
CREATE INDEX runtime_runs_started ON runtime_runs(started_ms DESC, id);
CREATE INDEX runtime_runs_definition ON runtime_runs(project_id, def_id, started_ms DESC, id);
CREATE INDEX runtime_runs_live ON runtime_runs(started_ms DESC, id) WHERE live=1;
";

// `live=1` stays a literal: SQLite uses a partial index only when the text of the
// query implies its condition. With a project condition the index is also named,
// or SQLite reads every run of that project through an index that starts with it.
pub(crate) const LIVE_SERVICES: &str = "SELECT body FROM runtime_runs INDEXED BY runtime_runs_live WHERE live=1 AND project_id=?1 AND (?2 IS NULL OR (def_id=?2 AND json_extract(body,'$.worktree') IS ?3)) AND json_extract(body,'$.run.kind')='service' ORDER BY json_extract(body,'$.run.ready') DESC,started_ms DESC,id";
pub(crate) const REPRESENTATIVE_LIVE: &str = "SELECT body FROM runtime_runs INDEXED BY runtime_runs_live WHERE live=1 AND project_id=?1 AND def_id=?2 AND json_extract(body,'$.run.kind')!='agentTest' ORDER BY started_ms DESC,id LIMIT 1";
pub(crate) const REPRESENTATIVE_NEWEST: &str = "SELECT body FROM runtime_runs WHERE project_id=?1 AND def_id=?2 AND json_extract(body,'$.run.kind')!='agentTest' ORDER BY started_ms DESC,id LIMIT 1";
pub(crate) const HAS_LIVE_SERVICES: &str = "SELECT EXISTS(SELECT 1 FROM runtime_runs WHERE live=1 AND json_extract(body,'$.run.kind')='service')";
pub(crate) const LIVE_SERVICE_IDS: &str = "SELECT id FROM runtime_runs WHERE live=1 AND json_extract(body,'$.run.kind')='service' ORDER BY started_ms DESC,id";
pub(crate) const LIVE_RUNS: &str =
    "SELECT body FROM runtime_runs WHERE live=1 ORDER BY started_ms DESC,id";
// Ordering by id would make SQLite walk the whole table in primary key order.
pub(crate) const LIVE_UNIT_RUNS: &str = "SELECT json_extract(body,'$.run.unit'),id,project_id,json_extract(body,'$.run.defId') FROM runtime_runs WHERE live=1 ORDER BY started_ms DESC,id";
pub(crate) const SUMMARY: &str = "SELECT count(*),count(CASE WHEN json_extract(body,'$.run.kind')='service' THEN 1 END) FROM runtime_runs WHERE live=1";

#[derive(Clone, Copy)]
pub(crate) struct Filters<'a> {
    pub project: Option<&'a str>,
    pub agent: Option<&'a str>,
    pub definition: Option<&'a str>,
}

impl Filters<'_> {
    /// What a cursor carries so that it cannot continue another list.
    pub(crate) fn key(&self) -> String {
        let values = serde_json::json!([self.project, self.agent, self.definition]).to_string();
        let mut key = format!("{:x}", Sha256::digest(values.as_bytes()));
        key.truncate(16);
        key
    }
}

/// The conditions an index can use are written only when in use: an optional-OR
/// form of them would keep SQLite from seeking. The others are always there.
pub(crate) fn list_sql(project: bool, definition: bool, after: bool) -> String {
    let project = if project {
        "project_id=:project"
    } else {
        ":project IS NULL"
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
        "SELECT started_ms,id,body FROM runtime_runs \
         WHERE {project}{definition}{after} \
           AND (:agent IS NULL OR (json_extract(body,'$.run.kind')='agentTest' AND COALESCE(json_extract(body,'$.run.agentId'), json_extract(body,'$.worktree'))=:agent)) \
         ORDER BY started_ms DESC,id LIMIT :limit"
    )
}

/// One row of a page: its place in the order, and the run if its body can be read.
pub(crate) struct Listed {
    pub started_ms: i64,
    pub id: String,
    pub run: Option<StoredRun>,
}

/// Newest first; `after` is the start time and ID of the row before the page.
pub(crate) fn list(
    tx: &Transaction<'_>,
    filters: Filters<'_>,
    after: Option<(i64, &str)>,
    limit: u32,
) -> rusqlite::Result<Vec<Listed>> {
    let query = list_sql(
        filters.project.is_some(),
        filters.definition.is_some(),
        after.is_some(),
    );
    let mut params: Vec<(&str, &dyn ToSql)> = vec![
        (":project", &filters.project),
        (":agent", &filters.agent),
        (":limit", &limit),
    ];
    if let Some(definition) = &filters.definition {
        params.push((":definition", definition));
    }
    if let Some((started, id)) = &after {
        params.push((":started", started));
        params.push((":id", id));
    }
    tx.prepare(&query)?
        .query_map(params.as_slice(), |r| {
            Ok(Listed {
                started_ms: r.get(0)?,
                id: r.get(1)?,
                run: run_store::decode(r.get(2)?).ok(),
            })
        })?
        .collect()
}
