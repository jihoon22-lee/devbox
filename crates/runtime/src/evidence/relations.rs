use super::*;
use rusqlite::{OptionalExtension, Transaction, params};

fn read(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<RunLineage>> {
    let text = tx
        .prepare_cached("SELECT body FROM runtime_lineage WHERE run_id=?1")?
        .query_row([id], |r| r.get::<_, String>(0))
        .optional()?;
    Ok(text
        .and_then(|s| serde_json::from_str::<RunLineage>(&s).ok())
        .filter(|s| s.run_id == id))
}

pub(super) fn save(tx: &Transaction<'_>, row: &RunLineage) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO runtime_lineage(run_id,previous,body) VALUES(?1,?2,?3)
        ON CONFLICT(run_id) DO UPDATE SET previous=excluded.previous,body=excluded.body",
        params![row.run_id, row.previous, encode(row)?],
    )?;
    Ok(())
}
pub(crate) fn lineage(tx: &Transaction<'_>, run: &Run) -> rusqlite::Result<RunLineage> {
    let mut row = read(tx, &run.id)?
        .filter(|r| r.started_ms == run.started_ms)
        .unwrap_or_else(|| RunLineage {
            run_id: run.id.clone(),
            started_ms: run.started_ms,
            origin: RunOrigin::Unknown,
            previous: None,
            blocked_by: None,
            blocked: Vec::new(),
            dependencies: Vec::new(),
        });
    // A manual restart can reuse a run ID. Never attach a later attempt to a
    // recheck of the old one, even when both commands have the same name.
    if let Some(earlier) = row.previous.as_deref() {
        let origin = read_proof(tx, &run.id)?.and_then(|p| p.original);
        let actual = match (run_store::get(tx, earlier)?, read_proof(tx, earlier)?) {
            (Some(stored), Some(p))
                if p.binding == binding(&stored) && p.attempt == stored.run.attempt_id =>
            {
                Some(retry::review(&stored, &p, None))
            }
            _ => None,
        };
        if origin.is_none() || actual != origin {
            row.previous = None;
        }
    }
    Ok(row)
}

pub(super) fn scope(owner: &RunOwner, cwd: &str) -> String {
    digest(&(owner.key(), cwd))
}

impl RuntimeService {
    pub async fn lineage(&self, p: RunId) -> R<RunLineage> {
        self.db
            .read(move |tx| {
                let Some(value) = run_store::get(tx, &p.run_id)? else {
                    return Ok(Err(RuntimeError::RunNotFound { id: p.run_id }));
                };
                Ok(Ok(lineage(tx, &value.run)?))
            })
            .await
            .internal("read actual dependencies")?
            .map_err(Fail::Domain)
    }

    // A dependency can fail before the requested process exists. Record the rejected start
    // with the real dependency, leaving its defining service, log and original cause intact.
    pub(crate) async fn blocked_start(
        &self,
        run: Run,
        blocked: BlockedStart,
        rejected: Vec<(String, String)>,
    ) -> R<()> {
        let owner = RunOwner::of(run.project_id.as_deref());
        let hub = self.hub.clone();
        let subject = owner.clone();
        let area = self.area_rev.clone();
        self.db
            .write_checked_with_commit(
                move |tx| {
                    let Some(stored) = run_store::get(tx, &run.id)? else {
                        return Ok(Err(RuntimeError::StateChanged));
                    };
                    if stored.run.started_ms != run.started_ms {
                        return Ok(Err(RuntimeError::StateChanged));
                    }
                    let mut row = lineage(tx, &run)?;
                    for (name,cwd) in rejected{
                        tx.execute("INSERT INTO runtime_blocked(scope,requested,at_ms,run_id) VALUES(?1,?2,?3,?4)
                            ON CONFLICT(scope,requested) DO UPDATE SET at_ms=excluded.at_ms,run_id=excluded.run_id",
                            params![scope(&subject,&cwd),name,blocked.at_ms,run.id])?;
                    }
                    row.blocked.insert(0, blocked);
                    row.blocked.truncate(16);
                    save(tx, &row)?;
                    Ok(Ok(()))
                },
                move |_, rev| crate::service::publish_changed(&hub, &area, &owner, rev),
            )
            .await
            .internal("record blocked request")??;
        Ok(())
    }
}

/// A successful recheck resolves its own ancestors only. Unrelated failed definitions in
/// the same work folder remain open even when the most recent execution succeeded.
pub(super) fn history(tx: &Transaction<'_>, selected: &StoredRun) -> rusqlite::Result<History> {
    let mut children = tx.prepare_cached(
        "SELECT run_id FROM runtime_lineage WHERE previous=?1 ORDER BY rowid DESC LIMIT 33",
    )?;
    let mut rechecks = Vec::new();
    for child in children.query_map([&selected.run.id], |r| r.get::<_, String>(0))? {
        let id = child?;
        if let Some(other) = run_store::get(tx, &id)?
            && same_scope(selected, &other)
            && other.run.def_id == selected.run.def_id
            && lineage(tx, &other.run)?.previous.as_ref() == Some(&selected.run.id)
        {
            rechecks.push(id);
        }
    }
    let mut limited = rechecks.len() > 32;
    rechecks.truncate(32);
    let owner = RunOwner::of(selected.run.project_id.as_deref());
    let mut recent=tx.prepare_cached("SELECT id,body,owner,project_id FROM runtime_runs WHERE owner=?1 ORDER BY started_ms DESC,id LIMIT 129")?;
    let mut rows = recent.query([owner.key()])?;
    let mut previous = std::collections::HashMap::new();
    let mut passed = Vec::new();
    let mut failures = Vec::new();
    for index in 0..=128 {
        let Some(row) = rows.next()? else {
            break;
        };
        if index == 128 {
            limited = true;
            break;
        }
        let Some(stored) = run_store::decode(tx, row)? else {
            limited = true;
            continue;
        };
        if stored.run.kind == RunKind::Service || !same_scope(selected, &stored) {
            continue;
        }
        let invocation = binding(&stored);
        let run = stored.run;
        if let Some(earlier) = lineage(tx, &run)?.previous {
            previous.insert(run.id.clone(), (earlier, run.def_id.clone()));
        }
        if success(&run) {
            if read_proof(tx, &run.id)?.is_some_and(|p| {
                p.ended
                    && p.binding == invocation
                    && p.dependency_current
                    && p.before.is_some()
                    && p.before == p.after
                    && p.attempt == run.attempt_id
            }) {
                passed.push((run.id, run.def_id));
            }
        } else if run.state == RunState::Failed
            || run.state == RunState::Exited
                && run
                    .exit
                    .as_ref()
                    .is_some_and(|e| e.signal.is_some() || e.code.is_some_and(|n| n != 0))
        {
            failures.push(FailedCheck {
                run_id: run.id,
                definition: run.def_id,
            });
        }
    }
    let mut resolved = std::collections::HashSet::new();
    for (mut id, def) in passed {
        while let Some((earlier, name)) = previous.get(&id) {
            if &def != name || !resolved.insert((earlier.clone(), def.clone())) {
                break;
            }
            id = earlier.clone();
        }
    }
    failures.retain(|row| !resolved.contains(&(row.run_id.clone(), row.definition.clone())));
    limited |= failures.len() > 24;
    failures.truncate(24);
    Ok(History {
        rechecks,
        limited,
        failures,
    })
}
pub(super) struct History {
    pub rechecks: Vec<String>,
    pub limited: bool,
    pub failures: Vec<FailedCheck>,
}

fn same_scope(a: &StoredRun, b: &StoredRun) -> bool {
    a.run.project_id == b.run.project_id
        && a.worktree == b.worktree
        && a.run.agent_id == b.run.agent_id
        && a.source_cwd == b.source_cwd
}
