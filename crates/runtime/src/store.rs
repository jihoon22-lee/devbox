use crate::{RunDef, owner_schema::project_of};
use rusqlite::{Transaction, params};

pub const MIGRATION_1: &str = "
CREATE TABLE runtime_definitions (
    project_id TEXT NOT NULL REFERENCES projects_projects(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY(project_id, id)
);";

pub(crate) fn definitions(tx: &Transaction<'_>, owner: &str) -> rusqlite::Result<Vec<RunDef>> {
    let mut query =
        tx.prepare("SELECT body FROM runtime_definitions WHERE owner=?1 ORDER BY id")?;
    query
        .query_map([owner], |row| {
            let body: String = row.get(0)?;
            serde_json::from_str(&body).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
        })?
        .collect()
}

pub(crate) fn define(tx: &Transaction<'_>, owner: &str, def: &RunDef) -> rusqlite::Result<()> {
    let body = serde_json::to_string(def)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    tx.execute(
        "INSERT INTO runtime_definitions(owner,project_id,id,body) VALUES(?1,?2,?3,?4) ON CONFLICT(owner,id) DO UPDATE SET body=excluded.body",
        params![owner, project_of(owner), def.id(), body],
    )?;
    Ok(())
}

pub(crate) fn undefine(tx: &Transaction<'_>, owner: &str, id: &str) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM runtime_definitions WHERE owner=?1 AND id=?2",
        params![owner, id],
    )?;
    Ok(())
}
