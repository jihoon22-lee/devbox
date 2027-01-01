//! History and task badges return only pinned header fields. SQLite checks
//! their consistency without returning any instruction or receipt body.
use super::*;
use devbox_core::current_rev;
use rusqlite::OptionalExtension;

// Row shape failures are local to this id. In particular, never downgrade
// transaction, I/O or database-level errors to missing data.
pub(super) fn damaged(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::InvalidQuery
            | rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::IntegralValueOutOfRange(..)
            | rusqlite::Error::FromSqlConversionFailure(..)
    )
}

pub(super) fn state(value: WorkflowState) -> &'static str {
    use WorkflowState::*;
    match value {
        Active => "active",
        Paused => "paused",
        Completed => "completed",
        Failed => "failed",
        Cancelled => "cancelled",
        Unconfirmed => "unconfirmed",
    }
}

fn parse(raw: &str) -> rusqlite::Result<WorkflowState> {
    use WorkflowState::*;
    [Active, Paused, Completed, Failed, Cancelled, Unconfirmed]
        .into_iter()
        .find(|v| state(*v) == raw)
        .ok_or(rusqlite::Error::InvalidQuery)
}

pub(super) fn step(value: StepState) -> &'static str {
    use StepState::*;
    match value {
        Pending => "pending",
        Awaiting => "awaiting",
        Dispatching => "dispatching",
        Running => "running",
        Success => "success",
        Failure => "failure",
        Unknown => "unknown",
        Skipped => "skipped",
        Unconfirmed => "unconfirmed",
    }
}

pub(super) fn awaiting(run: &WorkflowRun) -> usize {
    run.steps
        .iter()
        .filter(|p| p.state == StepState::Awaiting)
        .count()
}

fn header(id: String, name: String, version: u32) -> rusqlite::Result<WorkflowHeader> {
    if version == 0
        || uuid(&id, false).is_err()
        || engine::validation::text(&name, 200, false).is_err()
    {
        return invalid();
    }
    Ok(WorkflowHeader { id, name, version })
}

fn run_header(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkflowRunHeader> {
    let id: String = row.get(0)?;
    let definition_id = row.get::<_, String>(1).unwrap_or_default();
    let version = row.get::<_, u32>(3).unwrap_or_default();
    let definition = row
        .get::<_, String>(2)
        .and_then(|name| header(definition_id.clone(), name, version));
    let change = row.get::<_, u32>(4).unwrap_or_default();
    let state = row.get::<_, String>(5).and_then(|s| parse(&s));
    let awaiting = row.get::<_, u32>(6);
    let updated_ms = row.get::<_, i64>(7).unwrap_or(-1);
    let valid = uuid(&id, true).is_ok()
        && definition.is_ok()
        && state.is_ok()
        && change != 0
        && awaiting.as_ref().is_ok_and(|v| *v <= 32)
        && updated_ms >= 0
        && row.get::<_, bool>(8)?;
    Ok(WorkflowRunHeader {
        id,
        definition: definition.unwrap_or_else(|_| WorkflowHeader {
            id: definition_id,
            name: "기록 확인 필요".into(),
            version,
        }),
        change,
        state: if valid {
            state?
        } else {
            WorkflowState::Unconfirmed
        },
        awaiting: if valid { awaiting? } else { 0 },
        updated_ms: updated_ms.max(0),
    })
}

pub(super) fn page(
    tx: &Transaction<'_>,
    query: WorkflowQuery,
) -> rusqlite::Result<Option<WorkflowList>> {
    let before = if let Some(id) = &query.before {
        let row = tx
            .query_row(
                "SELECT updated_ms FROM workflow_runs WHERE id=?1",
                [id],
                |row| row.get::<_, rusqlite::types::Value>(0),
            )
            .optional()?;
        let Some(time) = row else {
            return Ok(None);
        };
        Some(time)
    } else {
        None
    };
    let definitions = tx
        .prepare_cached(
            "SELECT id,name,version FROM workflow_definitions ORDER BY name,id LIMIT ?1",
        )?
        .query_map([PAGE], |row| header(row.get(0)?, row.get(1)?, row.get(2)?))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // An unreadable run must not make the rest of the page inaccessible.
    let mut statement=tx.prepare_cached("SELECT r.id,r.definition,v.name,r.version,r.sequence,r.state,r.awaiting,r.updated_ms,
        CASE WHEN length(CAST(r.body AS BLOB))>?5 OR NOT json_valid(r.body) THEN 0
        ELSE json_extract(r.body,'$.id') IS r.id AND json_extract(r.body,'$.state') IS r.state
          AND json_extract(r.body,'$.change') IS r.sequence
          AND json_extract(r.body,'$.definition') IS v.body
          AND json_extract(r.body,'$.bindings') IS r.bindings
          AND json_array_length(r.body,'$.steps') IS (SELECT count(*) FROM workflow_steps s WHERE s.run_id=r.id)
          AND NOT EXISTS (SELECT 1 FROM json_each(r.body,'$.steps') j
             WHERE NOT EXISTS(SELECT 1 FROM workflow_steps s WHERE s.run_id=r.id AND s.body=j.value))
          AND NOT EXISTS (SELECT 1 FROM workflow_steps s
             LEFT JOIN workflow_deliveries d ON d.run_id=s.run_id AND d.step=s.step
             WHERE s.run_id=r.id AND CASE WHEN length(CAST(s.body AS BLOB))>?6 OR NOT json_valid(s.body) THEN 1
             ELSE json_extract(s.body,'$.step') IS NOT s.step OR json_extract(s.body,'$.state') IS NOT s.state
               OR json_extract(s.body,'$.requestId') IS NOT d.request
               OR (d.request IS NOT NULL AND (d.body<>s.body OR d.state<>s.state OR json_extract(s.body,'$.cause') IS NOT d.cause))
             END)
        END
        FROM workflow_runs r LEFT JOIN workflow_revisions v ON v.id=r.definition AND v.version=r.version
        WHERE (?1 IS NULL OR (r.updated_ms,r.id)<(?1,?2))
          AND (?3 IS NULL OR EXISTS(SELECT 1 FROM workflow_steps s WHERE s.task=?3 AND s.run_id=r.id))
        ORDER BY r.updated_ms DESC,r.id DESC LIMIT ?4")?;
    let mut runs = statement
        .query_map(
            params![
                before,
                query.before,
                query.task,
                PAGE + 1,
                MAX_RUN,
                MAX_PROGRESS
            ],
            run_header,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next = if runs.len() > PAGE {
        runs.truncate(PAGE);
        runs.last().map(|r| r.id.clone())
    } else {
        None
    };
    Ok(Some(WorkflowList {
        definitions,
        runs,
        next,
        rev: current_rev(tx)?.to_string(),
    }))
}

// A cancelled owner may still have a real launch to reconcile. Read-only
// waits have no receipt and never consume an execution slot.
const LIVE_IDS:&str="SELECT id FROM workflow_runs WHERE state IN ('active','paused','unconfirmed')
    UNION SELECT run_id FROM workflow_deliveries WHERE state IN ('dispatching','running','unconfirmed')
    UNION SELECT run_id FROM workflow_steps WHERE state IN ('dispatching','running','unconfirmed')
    AND CASE WHEN json_valid(body) THEN json_extract(body,'$.requestId') IS NOT NULL ELSE 1 END";

pub(super) fn live_count(tx: &Transaction<'_>) -> rusqlite::Result<usize> {
    tx.prepare_cached(&format!("SELECT count(*) FROM ({LIVE_IDS})"))?
        .query_row([], |r| r.get(0))
}

pub(super) fn in_flight(tx: &Transaction<'_>) -> rusqlite::Result<usize> {
    // Count an unrecognized delivery state conservatively. A missing or
    // inconsistent receipt must not hide the independently persisted claim.
    tx.prepare_cached("SELECT count(*) FROM (
        SELECT run_id,step,request FROM workflow_deliveries WHERE state IN ('dispatching','running','unconfirmed')
        UNION SELECT run_id,step,request FROM workflow_deliveries
          WHERE state NOT IN ('dispatching','running','unconfirmed','success','failure','unknown')
        UNION SELECT run_id,step,CASE WHEN json_valid(body) THEN json_extract(body,'$.requestId') ELSE '' END
          FROM workflow_steps WHERE state IN ('dispatching','running','unconfirmed')
            AND CASE WHEN json_valid(body) THEN json_extract(body,'$.requestId') IS NOT NULL ELSE 1 END
        UNION SELECT r.id,json_extract(j.value,'$.step'),json_extract(j.value,'$.requestId')
          FROM workflow_runs r,json_each(CASE WHEN length(CAST(r.body AS BLOB))<=?1 AND json_valid(r.body)
              THEN r.body END,'$.steps') j
          WHERE r.state IN ('active','paused','unconfirmed') AND CASE WHEN j.type='object' THEN
            json_extract(j.value,'$.requestId') IS NOT NULL
            AND json_extract(j.value,'$.state') IN ('dispatching','running','unconfirmed') ELSE 0 END
    )")?.query_row([MAX_RUN],|r|r.get(0))
}

pub(super) fn live(tx: &Transaction<'_>) -> rusqlite::Result<Vec<WorkflowRun>> {
    let ids = tx
        .prepare_cached(&format!("{LIVE_IDS} ORDER BY 1 LIMIT ?1"))?
        .query_map([MAX_LIVE + 1], |r| r.get::<_, String>(0))?
        .filter(|item| !matches!(item,Err(e) if damaged(e)))
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut healthy = Vec::new();
    for id in ids {
        match grants::recoverable(tx, &id) {
            Ok(Some(run)) => healthy.push(run),
            Ok(None) => {}
            Err(e) if damaged(&e) => {}
            Err(e) => return Err(e),
        }
    }
    if healthy.len() > MAX_LIVE {
        return invalid();
    }
    Ok(healthy)
}
