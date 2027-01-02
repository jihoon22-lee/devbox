//! Cross-check independently persisted identities and claims before a run
//! can re-enter the scheduler. A missing receipt must never look unsent.
use super::*;
use crate::engine::validation::MAX_DEFINITION;
use rusqlite::OptionalExtension;

fn document(
    id: &str,
    name: String,
    version: u32,
    raw: String,
) -> rusqlite::Result<WorkflowDefinition> {
    let d: WorkflowDefinition =
        serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if version == 0 || d.id != id || d.version != version || d.name != name || validate(&d).is_err()
    {
        return invalid();
    }
    Ok(d)
}

pub(super) fn revision(
    tx: &Transaction<'_>,
    id: &str,
    version: u32,
) -> rusqlite::Result<Option<WorkflowDefinition>> {
    tx.prepare_cached(
        "SELECT name,CASE WHEN length(CAST(body AS BLOB))<=?3 THEN body END
        FROM workflow_revisions WHERE id=?1 AND version=?2",
    )?
    .query_row(params![id, version, MAX_DEFINITION], |row| {
        document(id, row.get(0)?, version, row.get(1)?)
    })
    .optional()
}

pub(super) fn definition(
    tx: &Transaction<'_>,
    id: &str,
) -> rusqlite::Result<Option<WorkflowDefinition>> {
    let d = tx
        .prepare_cached(
            "SELECT name,version,CASE WHEN length(CAST(body AS BLOB))<=?2 THEN body END
        FROM workflow_definitions WHERE id=?1",
        )?
        .query_row(params![id, MAX_DEFINITION], |row| {
            document(id, row.get(0)?, row.get(1)?, row.get(2)?)
        })
        .optional()?;
    if let Some(found) = &d
        && revision(tx, id, found.version)?.as_ref() != Some(found)
    {
        return invalid();
    }
    Ok(d)
}

fn related<'a>(step: &'a WorkflowStep, progress: &'a WorkflowProgress) -> Option<&'a str> {
    match &step.action {
        WorkflowAction::FollowUp { task, .. }
        | WorkflowAction::Wait {
            target: WorkflowWait::Task { id: task },
        } => Some(task),
        _ => progress.task.as_deref(),
    }
}

fn matching_steps(tx: &Transaction<'_>, run: &WorkflowRun) -> rusqlite::Result<()> {
    let mut query = tx.prepare_cached(
        "SELECT step,state,task,
        CASE WHEN length(CAST(body AS BLOB))<=?2 THEN body END FROM workflow_steps WHERE run_id=?1",
    )?;
    let mut rows = query.query(params![run.id, MAX_PROGRESS])?;
    let mut seen = 0;
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let Some((step, progress)) = run
            .definition
            .steps
            .iter()
            .zip(&run.steps)
            .find(|(_, p)| p.step == key)
        else {
            return invalid();
        };
        if row.get::<_, String>(1)? != listing::step(progress.state)
            || row.get::<_, Option<String>>(2)?.as_deref() != related(step, progress)
            || row.get::<_, String>(3)? != encode(progress)?
        {
            return invalid();
        }
        seen += 1;
    }
    if seen != run.steps.len() {
        return invalid();
    }
    Ok(())
}

fn matching_receipts(tx: &Transaction<'_>, run: &WorkflowRun) -> rusqlite::Result<()> {
    let mut query=tx.prepare_cached("SELECT step,cause,request,state,
        CASE WHEN length(CAST(body AS BLOB))<=?2 THEN body END FROM workflow_deliveries WHERE run_id=?1")?;
    let mut rows = query.query(params![run.id, MAX_PROGRESS])?;
    let mut seen = 0;
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let Some(progress) = run.steps.iter().find(|p| p.step == key) else {
            return invalid();
        };
        if progress.cause.as_ref() != Some(&row.get::<_, String>(1)?)
            || progress.request_id.as_ref() != Some(&row.get::<_, String>(2)?)
            || row.get::<_, String>(3)? != listing::step(progress.state)
            || row.get::<_, String>(4)? != encode(progress)?
        {
            return invalid();
        }
        seen += 1;
    }
    if seen != run.steps.iter().filter(|p| p.request_id.is_some()).count() {
        return invalid();
    }
    Ok(())
}

pub(super) fn get(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<WorkflowRun>> {
    let run = tx
        .prepare_cached(
            "SELECT definition,version,updated_ms,state,created_ms,sequence,awaiting,
        CASE WHEN length(CAST(bindings AS BLOB))<=?2 THEN bindings END,
        CASE WHEN length(CAST(body AS BLOB))<=?2 THEN body END FROM workflow_runs WHERE id=?1",
        )?
        .query_row(params![id, MAX_RUN], |row| {
            let raw: String = row.get(8)?;
            let run: WorkflowRun =
                serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
            if run.id != id
                || run.definition.id != row.get::<_, String>(0)?
                || run.definition.version != row.get::<_, u32>(1)?
                || run.updated_ms != row.get::<_, i64>(2)?
                || listing::state(run.state) != row.get::<_, String>(3)?
                || run.created_ms != row.get::<_, i64>(4)?
                || run.change != row.get::<_, u32>(5)?
                || listing::awaiting(&run) != row.get::<_, usize>(6)?
                || encode(&run.bindings)? != row.get::<_, String>(7)?
                || admission::check(&run).is_err()
            {
                return invalid();
            }
            Ok(run)
        })
        .optional()?;
    if let Some(r) = &run {
        if revision(tx, &r.definition.id, r.definition.version)?.as_ref() != Some(&r.definition) {
            return invalid();
        }
        matching_steps(tx, r)?;
        matching_receipts(tx, r)?;
    }
    Ok(run)
}

pub(super) fn write(
    tx: &Transaction<'_>,
    run: WorkflowRun,
    old: Option<&WorkflowRun>,
) -> Write<WorkflowRun> {
    let raw = encode(&run)?;
    if raw.len() > MAX_RUN {
        return reject(WorkflowError::Limit);
    }
    let state = listing::state(run.state);
    let awaiting = listing::awaiting(&run);
    if let Some(previous) = old {
        let updated = tx.execute(
            "UPDATE workflow_runs SET sequence=?1,updated_ms=?2,state=?3,awaiting=?4,body=?5
            WHERE id=?6 AND sequence=?7",
            params![
                run.change,
                run.updated_ms,
                state,
                awaiting,
                raw,
                run.id,
                previous.change
            ],
        )?;
        if updated != 1 {
            return reject(WorkflowError::Changed);
        }
    } else {
        tx.execute("INSERT INTO workflow_runs(id,definition,version,updated_ms,state,body,created_ms,sequence,awaiting,bindings)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![run.id,run.definition.id,run.definition.version,run.updated_ms,
            state,raw,run.created_ms,run.change,awaiting,encode(&run.bindings)?])?;
    }
    for (i, progress) in run.steps.iter().enumerate() {
        let prior = old.and_then(|value| value.steps.get(i));
        if prior == Some(progress) {
            continue;
        }
        let state = listing::step(progress.state);
        let body = encode(progress)?;
        if body.len() > MAX_PROGRESS {
            return reject(WorkflowError::Limit);
        }
        tx.execute("INSERT INTO workflow_steps(run_id,step,state,task,body) VALUES(?1,?2,?3,?4,?5)
            ON CONFLICT(run_id,step) DO UPDATE SET state=excluded.state,task=excluded.task,body=excluded.body",
            params![run.id,progress.step,state,related(&run.definition.steps[i],progress),body])?;
        let (Some(request), Some(cause)) = (&progress.request_id, &progress.cause) else {
            continue;
        };
        let statement = if prior.is_some_and(|p| p.request_id.is_some()) {
            "UPDATE workflow_deliveries SET state=?5,body=?6 WHERE run_id=?1 AND step=?2 AND cause=?3 AND request=?4"
        } else {
            "INSERT INTO workflow_deliveries(run_id,step,cause,request,state,body)
                VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT DO NOTHING"
        };
        if tx.execute(
            statement,
            params![run.id, progress.step, cause, request, state, body],
        )? != 1
        {
            return reject(WorkflowError::Changed);
        }
    }
    Ok(Ok(run))
}
