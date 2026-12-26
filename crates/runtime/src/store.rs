use crate::{RunDef, RunOwner};
use rusqlite::{Transaction, params};

pub const MIGRATION_1: &str = "
CREATE TABLE runtime_definitions (
    project_id TEXT NOT NULL REFERENCES projects_projects(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY(project_id, id)
);";

pub(crate) fn definitions(tx: &Transaction<'_>, owner: &RunOwner) -> rusqlite::Result<Vec<RunDef>> {
    let mut query =
        tx.prepare("SELECT body FROM runtime_definitions WHERE owner=?1 ORDER BY id")?;
    query
        .query_map([owner.key()], |row| {
            let body: String = row.get(0)?;
            serde_json::from_str(&body).map_err(|_| unreadable("invalid stored definition"))
        })?
        .collect()
}

pub(crate) fn define(tx: &Transaction<'_>, owner: &RunOwner, def: &RunDef) -> rusqlite::Result<()> {
    let body = serde_json::to_string(def)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    tx.execute(
        "INSERT INTO runtime_definitions(owner,project_id,id,body) VALUES(?1,?2,?3,?4) ON CONFLICT(owner,id) DO UPDATE SET body=excluded.body",
        params![owner.key(), owner.project_id(), def.id(), body],
    )?;
    Ok(())
}

pub(crate) fn undefine(tx: &Transaction<'_>, owner: &RunOwner, id: &str) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM runtime_definitions WHERE owner=?1 AND id=?2",
        params![owner.key(), id],
    )?;
    Ok(())
}

pub(crate) fn unreadable(message: &'static str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, message.into())
}
