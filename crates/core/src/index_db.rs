//! Rebuildable, independently versioned domain indexes. No backups or migrations.
use crate::{CoreError, db::DbConnections};
mod recovery;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use std::{path::Path, sync::mpsc};
use tokio::sync::oneshot;

#[derive(Clone)]
pub struct IndexDb {
    connections: DbConnections,
}

impl IndexDb {
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        let conn = recovery::open(path)?;
        Ok(Self {
            connections: DbConnections::new(path, conn)?,
        })
    }

    /// A domain can be the first reader of a damaged page. In that case
    /// discard the entire partial setup and initialize every domain once more.
    pub fn open_with_domains<T, E: From<CoreError>>(
        path: &Path,
        mut initialize: impl FnMut(&Self) -> Result<T, E>,
    ) -> Result<(Self, T), E> {
        let mut index = Self::open(path)?;
        let mut setup = initialize(&index);
        if setup.is_err() && recovery::marked(path) {
            drop(index);
            index = Self::open(path)?;
            setup = initialize(&index);
        }
        Ok((index, setup?))
    }

    /// Rebuild this domain when its version changes, returning whether to reindex.
    /// Domain names are lowercase ASCII letters followed by letters or digits.
    /// Underscores would overlap another domain's ownership; `index` and `sqlite`
    /// are reserved for metadata and SQLite internals.
    ///
    /// `create_sql` is trusted developer schema SQL, without transaction control.
    /// It must create only this domain's objects, without cross-domain foreign keys.
    /// This synchronous operation is intended for service initialization, before
    /// serving index requests.
    pub fn ensure_domain(
        &self,
        domain: &str,
        version: u32,
        create_sql: &str,
    ) -> Result<bool, CoreError> {
        self.ensure_domain_with_replay(domain, version, create_sql, |_| Ok(false))
    }

    /// Like [`Self::ensure_domain`], but also requests a feed for an unfinished
    /// rebuild. Only a matching version runs `needs_replay`, a read-only check
    /// of this domain's state in the same transaction as the version check.
    pub fn ensure_domain_with_replay(
        &self,
        domain: &str,
        version: u32,
        create_sql: &str,
        needs_replay: fn(&Transaction<'_>) -> rusqlite::Result<bool>,
    ) -> Result<bool, CoreError> {
        if !domain
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_lowercase)
            || !domain
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            || matches!(domain, "index" | "sqlite")
        {
            return Err(CoreError::DbInput("invalid index domain name".into()));
        }
        let domain = domain.to_owned();
        let create_sql = create_sql.to_owned();
        let (reply, wait) = mpsc::sync_channel(1);
        self.connections.dispatch(Box::new(move |conn| {
            let result = (|| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let stored: Option<u32> = tx.query_row(
                    "SELECT version FROM index_schema WHERE domain=?1",
                    [&domain],
                    |row| row.get(0),
                ).optional()?;
                if stored == Some(version) {
                    return needs_replay(&tx);
                }
                // Parent tables can precede their children in SQLite's table list.
                // Check domain-local references only once the rebuild is complete.
                // SQLite resets this pragma at transaction commit or rollback.
                tx.execute_batch("PRAGMA defer_foreign_keys=ON;")?;
                // Read literal names, not LIKE patterns: `_` is not a wildcard.
                // Virtual tables own their shadow tables and drop them themselves.
                let tables = {
                    let mut statement = tx.prepare("SELECT name FROM pragma_table_list WHERE schema='main' AND type IN ('table','virtual')")?;
                    statement.query_map([], |row| row.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                };
                let prefix = format!("{domain}_");
                for table in tables.into_iter().filter(|name| name.starts_with(&prefix)) {
                    tx.execute_batch(&format!("DROP TABLE \"{}\";", table.replace('"', "\"\"")))?;
                }
                tx.execute_batch(&create_sql)?;
                tx.execute("INSERT INTO index_schema(domain,version) VALUES (?1,?2) ON CONFLICT(domain) DO UPDATE SET version=excluded.version", rusqlite::params![domain, version])?;
                tx.commit()?;
                Ok(true)
            })();
            let result = result.map_err(CoreError::Db);
            if result.as_ref().is_err_and(recovery::damaged) {
                // The old writer exits asynchronously after the failed setup.
                let _ = conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true);
            }
            let _ = reply.send(result);
        }))?;
        wait.recv()
            .map_err(|_| CoreError::DbClosed)?
            .inspect_err(|e| recovery::mark(self.connections.path(), e))
    }

    /// Run an atomic index update on the dedicated writer.
    pub async fn write<T, F>(&self, f: F) -> Result<T, CoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> rusqlite::Result<T> + Send + 'static,
    {
        let (reply, wait) = oneshot::channel();
        self.connections.dispatch(Box::new(move |conn| {
            let result = (|| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let value = f(&tx)?;
                tx.commit()?;
                Ok(value)
            })();
            let result = result.map_err(CoreError::Db);
            if let Err(error) = &result
                && let Some(path) = conn.path()
            {
                recovery::mark(Path::new(path), error);
            }
            let _ = reply.send(result);
        }))?;
        wait.await.map_err(|_| CoreError::DbClosed)?
    }

    /// Read one consistent snapshot through the shared read-only connection pool.
    pub async fn read<T, F>(&self, f: F) -> Result<T, CoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> rusqlite::Result<T> + Send + 'static,
    {
        self.connections
            .read(f)
            .await
            .inspect_err(|e| recovery::mark(self.connections.path(), e))
    }
}

#[cfg(test)]
thread_local!(static LIMIT_NEW_INDEX: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

#[test]
fn a_full_disk_during_rebuild_leaves_the_damaged_set_in_place() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("index.db");
    let files = [
        "index.db",
        "index.db-wal",
        "index.db-shm",
        "index.db.broken",
    ];
    for name in files {
        std::fs::write(root.path().join(name), name)?;
    }
    LIMIT_NEW_INDEX.set(true);
    let opened = IndexDb::open(&path);
    LIMIT_NEW_INDEX.set(false);
    assert!(
        matches!(opened, Err(CoreError::Db(e)) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull))
    );
    for name in files {
        assert_eq!(std::fs::read_to_string(root.path().join(name))?, name);
    }
    assert!(!root.path().join("index.db.new").exists());
    Ok(())
}
