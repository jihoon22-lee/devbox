//! Lightweight navigation between tasks. Linking never starts, delegates or transfers a task.

use crate::{AgentsError, AgentsService, GetAgent, events, service::Result, task_info::reference};
use devbox_core::current_rev;
use devbox_protocol::{Done, Internal};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use ts_rs::TS;

// One response is bounded, including the worst case of escaped task identifiers.
const MAX_CHILDREN: u32 = 512;
const MAX_DEPTH: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TaskLinkKind {
    Side,
    Handover,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskLink {
    pub id: String,
    pub origin: String,
    pub kind: TaskLinkKind,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskLinks {
    pub origin: Option<TaskLink>,
    pub children: Vec<TaskLink>,
}

fn decode(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskLink> {
    let link = TaskLink {
        id: row.get(0)?,
        origin: row.get(1)?,
        kind: match row.get::<_, String>(2)?.as_str() {
            "side" => TaskLinkKind::Side,
            "handover" => TaskLinkKind::Handover,
            _ => return Err(rusqlite::Error::InvalidQuery),
        },
    };
    if !reference(&link.id, 256) || !reference(&link.origin, 256) || link.id == link.origin {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(link)
}

fn exists(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached("SELECT 1 FROM agents_tasks WHERE id=?1")?
        .exists([id])
}

fn parent(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<TaskLink>> {
    tx.prepare_cached("SELECT task,origin,kind FROM agents_links WHERE task=?1")?
        .query_row([id], decode)
        .optional()
}

enum Unchanged {
    Already(u64),
    Rejected(AgentsError),
}

fn connect(
    tx: &Transaction<'_>,
    link: TaskLink,
) -> rusqlite::Result<std::result::Result<TaskLink, Unchanged>> {
    use Unchanged::{Already, Rejected};
    for task in [&link.id, &link.origin] {
        if !exists(tx, task)? {
            return Ok(Err(Rejected(AgentsError::NotFound { id: task.clone() })));
        }
    }
    if let Some(existing) = parent(tx, &link.id)? {
        return Ok(Err(if existing == link {
            Already(current_rev(tx)?)
        } else {
            Rejected(AgentsError::ListChanged)
        }));
    }
    // Also stop safely at a pre-existing cycle. Only identifiers are read in this transaction.
    let mut visited = HashSet::from([link.id.clone()]);
    let mut ancestor = link.origin.clone();
    loop {
        if visited.len() > MAX_DEPTH || !visited.insert(ancestor.clone()) {
            return Ok(Err(Rejected(AgentsError::InvalidInput)));
        }
        let Some(next) = parent(tx, &ancestor)? else {
            break;
        };
        ancestor = next.origin;
    }
    let count: u32 = tx.query_row(
        "SELECT count(*) FROM agents_links WHERE origin=?1",
        [&link.origin],
        |row| row.get(0),
    )?;
    if count >= MAX_CHILDREN {
        return Ok(Err(Rejected(AgentsError::InvalidInput)));
    }
    let kind = match link.kind {
        TaskLinkKind::Side => "side",
        TaskLinkKind::Handover => "handover",
    };
    tx.execute(
        "INSERT INTO agents_links(task,origin,kind) VALUES(?1,?2,?3)",
        params![link.id, link.origin, kind],
    )?;
    Ok(Ok(link))
}

impl AgentsService {
    pub async fn task_links(&self, p: GetAgent) -> Result<TaskLinks> {
        if !reference(&p.id, 256) {
            return Err(AgentsError::InvalidInput.into());
        }
        let id = p.id;
        let lookup = id.clone();
        let links = self.db.read(move |tx| {
            if !exists(tx,&lookup)? {
                return Ok(None);
            }
            let origin = parent(tx,&lookup)?;
            let mut statement = tx.prepare_cached(
                "SELECT task,origin,kind FROM agents_links WHERE origin=?1 ORDER BY task LIMIT ?2")?;
            let children = statement.query_map(params![lookup, MAX_CHILDREN + 1],decode)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if children.len() > MAX_CHILDREN as usize {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(Some(TaskLinks { origin, children }))
        }).await.internal("read task links")?;
        links.ok_or_else(|| AgentsError::NotFound { id }.into())
    }

    pub async fn link_task(&self, p: TaskLink) -> Result<Done> {
        if !reference(&p.id, 256) || !reference(&p.origin, 256) || p.id == p.origin {
            return Err(AgentsError::InvalidInput.into());
        }
        let hub = self.hub.clone();
        let outcome = self
            .db
            .write_checked_with_commit(
                move |tx| connect(tx, p),
                move |link, rev| {
                    events::changed_id(&hub, &link.id, rev);
                    events::changed_id(&hub, &link.origin, rev);
                },
            )
            .await
            .internal("link tasks")?;
        let rev = match outcome {
            Ok((_, rev)) | Err(Unchanged::Already(rev)) => rev,
            Err(Unchanged::Rejected(error)) => return Err(error.into()),
        };
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
