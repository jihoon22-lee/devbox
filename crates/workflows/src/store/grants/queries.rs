//! Grant lists, status badges and their revision are read from one snapshot.
//! A locally damaged approval never disables other owners' recovery.
use super::*;
use devbox_core::current_rev;

const GRANT_PAGE: usize = 20;

fn readable(tx: &Transaction<'_>, ids: Vec<String>) -> rusqlite::Result<Vec<Grant>> {
    let mut result = vec![];
    for id in ids {
        match ledger::by_run(tx, &id) {
            Ok(Some(g)) => result.push(g),
            Ok(None) => {}
            Err(e) if listing::damaged(&e) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(result)
}

fn page(tx: &Transaction<'_>, q: AutomationQuery) -> rusqlite::Result<Option<AutomationList>> {
    let cursor = if let Some(before) = &q.before {
        let Some(time) = tx
            .prepare_cached("SELECT accepted_ms FROM workflow_grants WHERE grant_id=?1")?
            .query_row([before], |row| row.get::<_, i64>(0))
            .optional()?
        else {
            return Ok(None);
        };
        Some(time)
    } else {
        None
    };
    // Stop the indexed scan only after the cursor fields have been checked.
    // A partially recovered row must not strand the rest of the history.
    let mut rows = tx
        .prepare_cached(
            "SELECT run_id,grant_id,accepted_ms FROM workflow_grants g
         WHERE (?1 IS NULL OR (accepted_ms,grant_id)<(?1,?2))
           AND (?3 IS NULL OR run_id=?3)
           AND (?4 IS NULL OR g.task=?4 OR EXISTS
             (SELECT 1 FROM workflow_steps s WHERE s.task=?4 AND s.run_id=g.run_id))
         ORDER BY accepted_ms DESC,grant_id DESC",
        )?
        .query_map(params![cursor, q.before, q.run_id, q.task], |row| {
            let run: String = row.get(0)?;
            let grant: String = row.get(1)?;
            if uuid(&run, true).is_err() || uuid(&grant, true).is_err() || row.get::<_, i64>(2)? < 0
            {
                return invalid();
            }
            Ok((run, grant))
        })?
        .filter(|r| !matches!(r, Err(e) if listing::damaged(e)))
        .take(GRANT_PAGE + 1)
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next = if rows.len() > GRANT_PAGE {
        rows.truncate(GRANT_PAGE);
        rows.last().map(|(_, id)| id.clone())
    } else {
        None
    };
    let items = readable(tx, rows.into_iter().map(|(id, _)| id).collect())?;
    Ok(Some(AutomationList {
        items,
        next,
        rev: current_rev(tx)?.to_string(),
    }))
}

/// Locate each potentially executing owner once, using independent indexes.
/// A missing receipt is a warning, not evidence that the work has stopped.
fn status(tx: &Transaction<'_>) -> rusqlite::Result<AutomationStatus> {
    let mut result = AutomationStatus {
        active: 0,
        executing: 0,
        uncertain: 0,
        rev: current_rev(tx)?.to_string(),
    };
    let ids = tx.prepare_cached(
        "SELECT run_id FROM workflow_grants WHERE phase IN ('armed','unconfirmed')
         UNION SELECT run_id FROM workflow_deliveries
           WHERE state IN ('dispatching','running','unconfirmed')
             AND (grant_id IS NOT NULL OR cause GLOB 'auto-*')
         UNION SELECT run_id FROM workflow_steps
           WHERE state IN ('dispatching','running','unconfirmed')
             AND CASE WHEN json_valid(body) THEN json_extract(body,'$.cause') GLOB 'auto-*' ELSE 1 END
         UNION SELECT r.id FROM workflow_runs r
           WHERE r.state IN ('active','paused','unconfirmed')
             AND EXISTS (SELECT 1 FROM workflow_grants g WHERE g.run_id=r.id)
         LIMIT ?1"
    )?.query_map([MAX_LIVE+1], |row|row.get::<_,String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if ids.len() > MAX_LIVE {
        return invalid();
    }
    for id in ids {
        match ledger::by_run(tx, &id) {
            Ok(Some(g)) => {
                result.active += u32::from(g.phase == Phase::Armed);
                for d in g.deliveries {
                    match d.state {
                        S::Dispatching | S::Running => result.executing += 1,
                        S::Unconfirmed => result.uncertain += 1,
                        _ => {}
                    }
                }
            }
            Ok(None) => result.uncertain += 1,
            Err(e) if listing::damaged(&e) => result.uncertain += 1,
            Err(e) => return Err(e),
        }
    }
    Ok(result)
}

impl WorkflowStore {
    pub async fn grant(&self, id: &str) -> R<Grant> {
        uuid(id, true)?;
        let id = id.to_owned();
        self.db
            .read(move |tx| ledger::by_id(tx, &id))
            .await
            .internal("read automation grant")?
            .ok_or(Error::NotFound.into())
    }

    pub async fn grant_for_run(&self, run: &str) -> R<Option<Grant>> {
        uuid(run, true)?;
        let run = run.to_owned();
        self.db
            .read(move |tx| ledger::by_run(tx, &run))
            .await
            .internal("read workflow approval")
    }

    pub async fn grants(&self, p: AutomationQuery) -> R<AutomationList> {
        for id in [&p.run_id, &p.before].into_iter().flatten() {
            uuid(id, true)?;
        }
        if let Some(task) = &p.task {
            opaque(task)?;
        }
        self.db
            .read(move |tx| page(tx, p))
            .await
            .internal("list automation grants")?
            .ok_or(Error::NotFound.into())
    }

    pub async fn active_grants(&self) -> R<Vec<Grant>> {
        self.db
            .read(|tx| {
                let ids = tx
                    .prepare_cached(
                        "SELECT run_id FROM workflow_grants
                WHERE phase='armed' ORDER BY run_id LIMIT ?1",
                    )?
                    .query_map([MAX_LIVE + 1], |r| r.get::<_, String>(0))?
                    .filter(|r| !matches!(r,Err(e) if listing::damaged(e)))
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let grants = readable(tx, ids)?;
                if grants.len() > MAX_LIVE {
                    return invalid();
                }
                Ok(grants)
            })
            .await
            .internal("load active automation grants")
    }

    pub async fn automation_status(&self) -> R<AutomationStatus> {
        self.db
            .read(status)
            .await
            .internal("count automation deliveries")
    }
}
