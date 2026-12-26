//! A published backup does not prove the first migration ever committed.
use super::*;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Source {
    pub(super) id: i64,
    rev: u64,
    pub(super) ticket: i64,
}

impl Source {
    pub(super) fn read(conn: &Connection) -> Result<Self, CoreError> {
        conn.execute(
            "INSERT OR IGNORE INTO core_meta(key,value) VALUES('database_id',random())",
            [],
        )?;
        let (id, ticket) = conn.query_row(
            "SELECT value,random() FROM core_meta WHERE key='database_id'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Self {
            id,
            rev: revision(conn)?,
            ticket,
        })
    }

    pub(super) fn resumes(&self, conn: &Connection, prior: &Self) -> rusqlite::Result<bool> {
        let pending: Option<i64> = conn
            .query_row(
                "SELECT value FROM core_meta WHERE key='migration_ticket'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(self.id == prior.id && self.rev == prior.rev && pending == Some(prior.ticket))
    }

    /// Keep the old inode under its own name before replacing the conventional name.
    pub(super) fn archive(&self, target: &Path, dir: &Path) -> Result<(), CoreError> {
        let archive = dir.join(format!("devbox-earlier-{:016x}.db", self.ticket));
        std::fs::hard_link(target, archive).map_err(crate::io_err("retain earlier snapshot"))?;
        sync_directory(dir)
    }
}

/// Only the database being migrated can prove progress, in the same commit as its schema.
pub(super) fn mark(tx: &Transaction<'_>, ticket: i64, done: bool) -> rusqlite::Result<()> {
    if done {
        tx.execute("DELETE FROM core_meta WHERE key='migration_ticket'", [])?;
    } else {
        tx.execute(
            "INSERT OR REPLACE INTO core_meta(key,value) VALUES('migration_ticket',?1)",
            [ticket],
        )?;
    }
    Ok(())
}

// An old receipt is the only authority for which backup to tighten.
pub(crate) fn owned_backup(receipt: &Path) -> Option<String> {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NOATIME: i32 = 0o1000000;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOATIME)
        .open(receipt)
        .ok()?;
    let prior = serde_json::from_reader::<_, Receipt>(std::io::BufReader::new(file)).ok()?;
    prior
        .name
        .strip_prefix("devbox-pre-")?
        .strip_suffix(".db")
        .filter(|s| valid_version(s))
        .map(|_| prior.name.clone())
}
