//! The approved input is immutable. Cross-check its own column, the active
//! run and the delivery rows, so losing a receipt cannot restore a budget.
use super::*;

pub(super) const MAX_GRANT: usize = 128 * 1024;

fn phase(v: Phase) -> &'static str {
    match v {
        Phase::Armed => "armed",
        Phase::Held => "held",
        Phase::Revoked => "revoked",
        Phase::Expired => "expired",
        Phase::Consumed => "consumed",
        Phase::Unconfirmed => "unconfirmed",
    }
}

fn approval(g: &Grant) -> rusqlite::Result<String> {
    encode(&(
        &g.request,
        &g.expect,
        &g.observation,
        &g.daemon_id,
        g.accepted_ms,
        &g.run_id,
    ))
}

pub(super) fn insert(tx: &Transaction<'_>, g: &Grant) -> rusqlite::Result<()> {
    tx.execute("INSERT INTO workflow_grants(run_id,grant_id,task,version,phase,accepted_ms,expires_ms,approval,body)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![g.run_id,g.id,direct(g),g.version,phase(g.phase),g.accepted_ms,g.request.expires_ms,
                approval(g)?,encode(g)?])?;
    Ok(())
}

pub(super) fn save(tx: &Transaction<'_>, g: &mut Grant, now: i64) -> rusqlite::Result<()> {
    let previous = g.version;
    g.version = previous
        .checked_add(1)
        .ok_or(rusqlite::Error::InvalidQuery)?;
    g.updated_ms = g.updated_ms.max(now);
    let body = encode(g)?;
    if body.len() > MAX_GRANT
        || tx.execute(
            "UPDATE workflow_grants SET phase=?1,version=?2,body=?3
                    WHERE grant_id=?4 AND run_id=?5 AND version=?6 AND approval=?7",
            params![
                phase(g.phase),
                g.version,
                body,
                g.id,
                g.run_id,
                previous,
                approval(g)?
            ],
        )? != 1
    {
        return invalid();
    }
    Ok(())
}

pub(super) fn synthetic(tx: &Transaction<'_>, run_id: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached("SELECT synthetic FROM workflow_runs WHERE id=?1")?
        .query_row([run_id], |row| row.get(0))
}

pub(super) fn model_call(action: &A) -> bool {
    matches!(action, A::Agent { .. } | A::FollowUp { .. })
}

pub(super) fn cause(value: &str) -> bool {
    value.strip_prefix("auto-").is_some_and(hash)
}

fn valid_receipts(tx: &Transaction<'_>, run: &WorkflowRun, g: &Grant) -> rusqlite::Result<()> {
    let mut statement = tx.prepare_cached(
        "SELECT step,request,cause,state,grant_id,at_ms,model_call FROM workflow_deliveries
         WHERE run_id=?1 AND (cause GLOB 'auto-*' OR grant_id IS NOT NULL)",
    )?;
    let mut rows = statement.query([&run.id])?;
    let mut count = 0;
    let mut calls = 0;
    while let Some(row) = rows.next()? {
        let request: String = row.get(1)?;
        let Some(d) = g.deliveries.iter().find(|d| d.request_id == request) else {
            return invalid();
        };
        let Some(step) = run.definition.steps.iter().find(|s| s.id == d.step) else {
            return invalid();
        };
        if !selected(g, &d.step)
            || !cause(&d.cause)
            || !within(g, d.at_ms)
            || d.at_ms > g.updated_ms
            || d.model_call != model_call(&step.action)
            || d.step != row.get::<_, String>(0)?
            || d.cause != row.get::<_, String>(2)?
            || listing::step(d.state) != row.get::<_, String>(3)?
            || g.id != row.get::<_, String>(4)?
            || d.at_ms != row.get::<_, i64>(5)?
            || d.model_call != row.get::<_, bool>(6)?
        {
            return invalid();
        }
        count += 1;
        calls += u32::from(d.model_call);
    }
    if count != g.deliveries.len() || calls != g.used {
        return invalid();
    }
    Ok(())
}

/// The caller has already checked the run against its revision, step and receipt rows.
pub(super) fn bound(tx: &Transaction<'_>, run: &WorkflowRun) -> rusqlite::Result<Option<Grant>> {
    let grant = tx
        .prepare_cached(
            "SELECT grant_id,version,phase,task,accepted_ms,expires_ms,
         CASE WHEN length(CAST(approval AS BLOB))<=?2 THEN approval END,
         CASE WHEN length(CAST(body AS BLOB))<=?2 THEN body END
         FROM workflow_grants WHERE run_id=?1",
        )?
        .query_row(params![run.id, MAX_GRANT], |row| {
            let doc: String = row.get(7)?;
            let g: Grant = serde_json::from_str(&doc).map_err(|_| rusqlite::Error::InvalidQuery)?;
            if validate_grant(&g).is_err()
                || g.run_id != run.id
                || g.id != row.get::<_, String>(0)?
                || g.version != row.get::<_, u32>(1)?
                || phase(g.phase) != row.get::<_, String>(2)?
                || direct(&g) != row.get::<_, Option<String>>(3)?.as_deref()
                || g.accepted_ms != row.get::<_, i64>(4)?
                || g.request.expires_ms != row.get::<_, i64>(5)?
                || approval(&g)? != row.get::<_, String>(6)?
            {
                return invalid();
            }
            Ok(g)
        })
        .optional()?;
    if let Some(g) = &grant {
        if direct(g).is_some() != synthetic(tx, &run.id)? {
            return invalid();
        }
        valid_receipts(tx, run, g)?;
    } else if run
        .steps
        .iter()
        .any(|s| s.cause.as_deref().is_some_and(cause))
        || synthetic(tx, &run.id)?
    {
        return invalid();
    }
    Ok(grant)
}

pub(super) fn by_run(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<Grant>> {
    match records::get(tx, id)? {
        Some(run) => bound(tx, &run),
        None => Ok(None),
    }
}

pub(super) fn by_id(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<Grant>> {
    let run_id = tx
        .prepare_cached("SELECT run_id FROM workflow_grants WHERE grant_id=?1")?
        .query_row([id], |row| row.get::<_, String>(0))
        .optional()?;
    match run_id {
        Some(id) => by_run(tx, &id),
        None => Ok(None),
    }
}
