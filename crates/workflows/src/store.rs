//! One durable transaction covers the pinned graph, every step and every
//! external delivery claim. No task or runtime operation happens in the writer.
mod admission;
mod grants;
mod listing;
mod records;
pub(crate) use grants::approved_condition;
#[cfg(test)]
mod tests;

use crate::engine::validation::{opaque, uuid};
use crate::*;
use devbox_core::{Db, Hub};
use devbox_protocol::Internal;
use rusqlite::{Transaction, params};
use std::sync::Arc;

const MAX_LIVE: usize = 16;
const PAGE: usize = 100;
const MAX_RUN: usize = 1024 * 1024;
const MAX_PROGRESS: usize = 64 * 1024;
enum Stop<T> {
    Reject(WorkflowError),
    Replay(T),
}
type Write<T> = rusqlite::Result<Result<T, Stop<T>>>;
fn reject<T>(why: WorkflowError) -> Write<T> {
    Ok(Err(Stop::Reject(why)))
}
fn encode(value: &impl serde::Serialize) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|_| rusqlite::Error::InvalidQuery)
}
fn invalid<T>() -> rusqlite::Result<T> {
    Err(rusqlite::Error::InvalidQuery)
}

#[derive(Clone)]
pub struct WorkflowStore {
    db: Db,
    hub: Arc<Hub>,
}
impl WorkflowStore {
    pub fn new(db: Db, hub: Arc<Hub>) -> Self {
        Self { db, hub }
    }

    async fn commit<T: Send + 'static>(
        &self,
        id: String,
        write: impl FnOnce(&Transaction<'_>) -> Write<T> + Send + 'static,
    ) -> R<T> {
        let hub = self.hub.clone();
        let committed = self
            .db
            .write_checked_with_durability(true, write, move |_, rev| {
                hub.publish::<WorkflowsChangedTopic>(
                    rev,
                    &WorkflowChanged {
                        id,
                        rev: rev.to_string(),
                    },
                );
            })
            .await
            .internal("commit workflow")?;
        match committed {
            Ok((value, _)) | Err(Stop::Replay(value)) => Ok(value),
            Err(Stop::Reject(reason)) => Err(reason.into()),
        }
    }

    pub async fn save(&self, mut d: WorkflowDefinition) -> R<WorkflowDefinition> {
        validate(&d)?;
        self.commit(d.id.clone(),move|tx|{
            let previous=records::definition(tx,&d.id)?;
            if previous.as_ref().map_or(0,|old|old.version)!=d.version{return reject(WorkflowError::Changed);}
            if previous.is_none() && tx.prepare_cached("SELECT 1 FROM workflow_revisions WHERE id=?1")?.exists([&d.id])?{
                return reject(WorkflowError::Changed);
            }
            if previous.is_none() && tx.query_row("SELECT count(*) FROM workflow_definitions",[],|r|r.get::<_,usize>(0))?>=PAGE{
                return reject(WorkflowError::Limit);
            }
            let Some(version)=d.version.checked_add(1) else{return reject(WorkflowError::Limit);};
            d.version=version;
            let body=encode(&d)?;
            if body.len()>engine::validation::MAX_DEFINITION{return reject(WorkflowError::Limit);}
            tx.execute("INSERT INTO workflow_revisions(id,version,name,body) VALUES (?1,?2,?3,?4)",params![d.id,d.version,d.name,body])?;
            tx.execute("INSERT INTO workflow_definitions(id,version,name,body) VALUES (?1,?2,?3,?4)
                ON CONFLICT(id) DO UPDATE SET version=excluded.version,name=excluded.name,body=excluded.body",
                params![d.id,d.version,d.name,body])?;
            Ok(Ok(d))
        }).await
    }

    pub async fn definition(&self, id: &str) -> R<WorkflowDefinition> {
        uuid(id, false)?;
        let id = id.to_owned();
        let found = self
            .db
            .read(move |tx| records::definition(tx, &id))
            .await
            .internal("read workflow")?;
        found.ok_or(WorkflowError::NotFound.into())
    }

    pub async fn revision(&self, p: WorkflowRevision) -> R<WorkflowDefinition> {
        uuid(&p.id, false)?;
        if p.version == 0 {
            return Err(WorkflowError::InvalidInput.into());
        }
        let found = self
            .db
            .read(move |tx| records::revision(tx, &p.id, p.version))
            .await
            .internal("read workflow revision")?;
        found.ok_or(WorkflowError::NotFound.into())
    }

    pub async fn list(&self, p: WorkflowQuery) -> R<WorkflowList> {
        if let Some(id) = &p.before {
            uuid(id, true)?;
        }
        if let Some(task) = &p.task {
            opaque(task)?;
        }
        let page = self
            .db
            .read(move |tx| listing::page(tx, p))
            .await
            .internal("list workflows")?;
        page.ok_or(WorkflowError::NotFound.into())
    }

    pub async fn get(&self, id: &str) -> R<WorkflowRun> {
        uuid(id, true)?;
        let id = id.to_owned();
        let found = self
            .db
            .read(move |tx| records::get(tx, &id))
            .await
            .internal("read workflow run")?;
        found.ok_or(WorkflowError::NotFound.into())
    }

    pub async fn live(&self) -> R<Vec<WorkflowRun>> {
        self.db
            .read(listing::live)
            .await
            .internal("recover workflow runs")
    }

    /// Use the durable claims themselves, including unreadable or cancelled
    /// owners that the scheduler must not process as active graphs.
    pub async fn in_flight(&self) -> R<usize> {
        self.db
            .read(listing::in_flight)
            .await
            .internal("count workflow deliveries")
    }

    pub async fn create(&self, run: WorkflowRun) -> R<WorkflowRun> {
        admission::check(&run)?;
        if run.change != 1
            || run
                != new_run(
                    run.id.clone(),
                    run.definition.clone(),
                    run.bindings.clone(),
                    run.created_ms,
                )
        {
            return Err(WorkflowError::InvalidInput.into());
        }
        self.commit(run.id.clone(), move |tx| {
            if let Some(old) = records::get(tx, &run.id)? {
                if old.definition == run.definition && old.bindings == run.bindings {
                    // Roll back a lookup without consuming a revision or publishing a new start.
                    return Ok(Err(Stop::Replay(old)));
                }
                return reject(WorkflowError::Changed);
            }
            let Some(current) = records::definition(tx, &run.definition.id)? else {
                return reject(WorkflowError::NotFound);
            };
            if current != run.definition {
                return reject(WorkflowError::Changed);
            }
            if admission::live(run.state) && listing::live_count(tx)? >= MAX_LIVE {
                return reject(WorkflowError::Busy);
            }
            records::write(tx, run, None)
        })
        .await
    }

    pub async fn update(&self, run: WorkflowRun, now: i64) -> R<WorkflowRun> {
        uuid(&run.id, true)?;
        self.commit(run.id.clone(), move |tx| {
            let Some(old) = records::get(tx, &run.id)? else {
                return reject(WorkflowError::NotFound);
            };
            grants::update(tx, &old, run, now)
        })
        .await
    }
}

fn advance(
    tx: &Transaction<'_>,
    old: &WorkflowRun,
    mut run: WorkflowRun,
    now: i64,
) -> Write<WorkflowRun> {
    if let Err(reason) = admission::transition(old, &run) {
        return reject(reason);
    }
    grants::settle_direct(tx, &mut run)?;
    let Some(change) = run.change.checked_add(1) else {
        return reject(WorkflowError::Limit);
    };
    run.change = change;
    run.updated_ms = now.max(old.updated_ms);
    if let Err(reason) = admission::check(&run) {
        return reject(reason);
    }
    let issuing = old
        .steps
        .iter()
        .zip(&run.steps)
        .filter(|(previous, next)| previous.request_id.is_none() && next.request_id.is_some())
        .count();
    if issuing > 0 && listing::in_flight(tx)?.saturating_add(issuing) > 2 {
        return reject(WorkflowError::Busy);
    }
    records::write(tx, run, Some(old))
}
