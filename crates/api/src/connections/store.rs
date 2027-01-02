//! Local receipts never contain the outgoing request, credentials or HTTP headers.
//! A compact header is sufficient for history and recovery. Only inspect a body on demand.
use super::{
    AgentConnection, ConnectionHistory, ConnectionList, ExternalDelivery, ExternalFault,
    ExternalHeader, ExternalHistory, ExternalState, ExternalTask, MAX_SNAPSHOT, now,
};
use devbox_core::current_rev;
use rusqlite::{OptionalExtension, Result, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};

const STORED_BODY: usize = MAX_SNAPSHOT + 128;
const HEADER: usize = 8192;
const CONNECTION: usize = 64 * 1024;
const PAGE: usize = 50;
pub(super) const MAX_CONNECTIONS: usize = 64;
pub(super) const MAX_TASKS: usize = 5000;

fn encode<T: Serialize>(value: &T, max: usize) -> Result<String> {
    let text = serde_json::to_string(value).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if text.len() > max {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(text)
}
fn decode<T: DeserializeOwned>(body: String) -> Result<T> {
    serde_json::from_str(&body).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(super) fn connection_count(tx: &Transaction<'_>) -> Result<usize> {
    tx.query_row(
        "SELECT COUNT(*) FROM api_agent_connections WHERE archived=0",
        [],
        |r| r.get(0),
    )
}
pub(super) fn connection(tx: &Transaction<'_>, id: &str) -> Result<Option<AgentConnection>> {
    tx.query_row(
        "SELECT version, CASE WHEN length(CAST(body AS BLOB))<=?2 THEN body END
     FROM api_agent_connections WHERE id=?1",
        params![id, CONNECTION],
        |row| {
            let value: AgentConnection = decode(row.get(1)?)?;
            if value.id != id || value.version != row.get::<_, u32>(0)? {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(value)
        },
    )
    .optional()
}

pub(super) fn list(tx: &Transaction<'_>, after: Option<String>) -> Result<ConnectionList> {
    let mut items = Vec::new();
    if after.is_none() {
        let mut stmt = tx.prepare(
            "SELECT id FROM api_agent_connections WHERE archived=0 ORDER BY id LIMIT ?1",
        )?;
        let mut rows = stmt.query([MAX_CONNECTIONS + 1])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let item = connection(tx, &id)?.ok_or(rusqlite::Error::InvalidQuery)?;
            if item.archived || items.len() >= MAX_CONNECTIONS {
                return Err(rusqlite::Error::InvalidQuery);
            }
            items.push(item);
        }
        items.sort_by(|a, b| (&a.config.name, &a.id).cmp(&(&b.config.name, &b.id)));
    }
    let mut archived = tx.prepare(
        "SELECT id FROM api_agent_connections WHERE archived=1 AND id>?1 ORDER BY id LIMIT ?2",
    )?;
    let mut ids = archived
        .query_map(params![after.unwrap_or_default(), PAGE + 1], |row| {
            row.get(0)
        })?
        .collect::<Result<Vec<String>>>()?;
    let next = if ids.len() > PAGE {
        Some(ids[PAGE - 1].clone())
    } else {
        None
    };
    ids.truncate(PAGE);
    for id in ids {
        let item = connection(tx, &id)?.ok_or(rusqlite::Error::InvalidQuery)?;
        if !item.archived {
            return Err(rusqlite::Error::InvalidQuery);
        }
        items.push(item);
    }
    Ok(ConnectionList {
        items,
        next,
        rev: current_rev(tx)?.to_string(),
    })
}

pub(super) fn put_connection(tx: &Transaction<'_>, item: &AgentConnection) -> Result<()> {
    tx.execute(
        "INSERT INTO api_agent_connections(id,version,body,archived) VALUES(?1,?2,?3,?4)
        ON CONFLICT(id) DO UPDATE SET version=excluded.version,body=excluded.body,archived=excluded.archived",
        params![item.id, item.version, encode(item, CONNECTION)?,item.archived],
    )?;
    Ok(())
}
pub(super) fn forget(tx: &Transaction<'_>, id: &str) -> Result<()> {
    // Only a connection that has never received a remote task may be physically deleted.
    tx.execute(
        "DELETE FROM api_agent_connections WHERE id=?1 AND NOT EXISTS
        (SELECT 1 FROM api_external_tasks WHERE connection=?1)",
        [id],
    )?;
    Ok(())
}

pub(super) fn task_count(tx: &Transaction<'_>, id: &str) -> Result<usize> {
    tx.query_row(
        "SELECT COUNT(*) FROM api_external_tasks WHERE connection=?1",
        [id],
        |r| r.get(0),
    )
}
pub(super) fn read_task(tx: &Transaction<'_>, id: &str, key: &str) -> Result<Option<ExternalTask>> {
    tx.query_row(
        "SELECT CASE WHEN length(CAST(header AS BLOB))<=?3 THEN header END,
         CASE WHEN length(CAST(body AS BLOB))<=?4 THEN body END,pending
         FROM api_external_tasks WHERE connection=?1 AND task=?2",
        params![id, key, HEADER, STORED_BODY],
        |r| {
            let task = ExternalTask {
                header: decode(r.get(0)?)?,
                snapshot: decode(r.get(1)?)?,
            };
            if task.header.id != key
                || task.header.connection != id
                || task.header.state != task.snapshot.state
                || task.header.remote_id != task.snapshot.remote_id
                || (task.header.delivery == ExternalDelivery::Pending) != r.get::<_, bool>(2)?
            {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(task)
        },
    )
    .optional()
}

pub(super) fn prior_receipt(tx: &Transaction<'_>, id: &str, key: &str) -> Result<Option<String>> {
    tx.query_row(
        "SELECT receipt FROM api_external_tasks WHERE connection=?1 AND task=?2",
        params![id, key],
        |row| row.get(0),
    )
    .optional()
}
pub(super) fn consumed(tx: &Transaction<'_>, id: &str, key: &str) -> Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM api_external_tasks WHERE connection=?1 AND cause=?2)",
        params![id, key],
        |row| row.get(0),
    )
}
pub(super) fn history(tx: &Transaction<'_>, p: &ConnectionHistory) -> Result<ExternalHistory> {
    let mut stmt = tx.prepare(
        "SELECT task, CASE WHEN length(CAST(header AS BLOB))<=?4 THEN header END
         FROM api_external_tasks WHERE connection=?1 AND (?2 IS NULL OR origin=?2)
         AND (?3 IS NULL OR (updated_ms,task)<(
            SELECT updated_ms,task FROM api_external_tasks WHERE connection=?1 AND task=?3))
         ORDER BY updated_ms DESC,task DESC LIMIT ?5",
    )?;
    let mut items = stmt
        .query_map(params![p.id, p.origin, p.before, HEADER, PAGE + 1], |row| {
            let header: ExternalHeader = decode(row.get(1)?)?;
            if header.connection != p.id || header.id != row.get::<_, String>(0)? {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(header)
        })?
        .collect::<Result<Vec<_>>>()?;
    let more = items.len() > PAGE;
    items.truncate(PAGE);
    Ok(ExternalHistory {
        items,
        more,
        rev: current_rev(tx)?.to_string(),
    })
}

pub(super) fn insert(
    tx: &Transaction<'_>,
    task: &ExternalTask,
    receipt: &str,
    cause: Option<&str>,
) -> Result<()> {
    let header = &task.header;
    tx.execute("INSERT INTO api_external_tasks(connection,task,updated_ms,header,body,receipt,pending,cause,origin)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![header.connection,header.id,header.updated_ms,encode(header,HEADER)?,encode(&task.snapshot,MAX_SNAPSHOT)?,
            receipt,header.delivery==ExternalDelivery::Pending,cause,header.origin])?;
    Ok(())
}
pub(super) fn update(tx: &Transaction<'_>, task: &ExternalTask) -> Result<()> {
    let header = &task.header;
    // An explicit remote rejection may be corrected by the user; an uncertain request stays reserved.
    let changed = tx.execute(
        "UPDATE api_external_tasks SET updated_ms=?3,header=?4,body=?5,pending=?6,cause=CASE WHEN ?7 THEN NULL ELSE cause END
        WHERE connection=?1 AND task=?2",
        params![
            header.connection,
            header.id,
            header.updated_ms,
            encode(header, HEADER)?,
            encode(&task.snapshot, STORED_BODY)?,
            header.delivery == ExternalDelivery::Pending,
            header.delivery==ExternalDelivery::Rejected
        ],
    )?;
    if changed != 1 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(())
}
pub(super) fn interrupted(tx: &Transaction<'_>) -> Result<Vec<(String, String)>> {
    tx.prepare("SELECT connection,task FROM api_external_tasks WHERE pending=1 LIMIT 128")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}
pub(super) fn recover(task: &mut ExternalTask) {
    task.header.update = task.header.update.saturating_add(1);
    task.header.updated_ms = now();
    task.header.delivery = ExternalDelivery::Unconfirmed;
    task.header.fault = Some(ExternalFault::Disconnected);
    task.header.state = ExternalState::Disconnected;
    task.snapshot.state = ExternalState::Disconnected;
}

#[cfg(test)]
mod tests;
