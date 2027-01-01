use devbox_core::Migration;
use rusqlite::{OptionalExtension, Transaction, params};
pub const MIGRATIONS: &[Migration] = &[Migration {
    domain: "secrets",
    version: 1,
    sql: "
CREATE TABLE secrets_key(id INTEGER PRIMARY KEY CHECK(id=1),key_id TEXT NOT NULL);
CREATE TABLE secrets_values(name TEXT PRIMARY KEY,key_id TEXT NOT NULL,sealed BLOB NOT NULL);
",
}];
pub fn key_id(tx: &Transaction<'_>) -> rusqlite::Result<Option<String>> {
    tx.query_row("SELECT key_id FROM secrets_key WHERE id=1", [], |r| {
        r.get(0)
    })
    .optional()
}
pub fn init(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
    tx.execute("INSERT INTO secrets_key(id,key_id) VALUES(1,?1)", [id])?;
    Ok(())
}
pub fn names(tx: &Transaction<'_>) -> rusqlite::Result<Vec<String>> {
    tx.prepare("SELECT name FROM secrets_values ORDER BY name")?
        .query_map([], |r| r.get(0))?
        .collect()
}
pub fn get(tx: &Transaction<'_>, name: &str) -> rusqlite::Result<Option<(String, Vec<u8>)>> {
    tx.query_row(
        "SELECT key_id,sealed FROM secrets_values WHERE name=?1",
        [name],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}
pub fn set(tx: &Transaction<'_>, name: &str, id: &str, blob: &[u8]) -> rusqlite::Result<()> {
    tx.execute("INSERT INTO secrets_values(name,key_id,sealed) VALUES(?1,?2,?3) ON CONFLICT(name) DO UPDATE SET key_id=excluded.key_id,sealed=excluded.sealed",params![name,id,blob])?;
    Ok(())
}
pub fn delete(tx: &Transaction<'_>, name: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM secrets_values WHERE name=?1", [name])?;
    Ok(())
}

pub fn reset(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM secrets_values", [])?;
    tx.execute("DELETE FROM secrets_key", [])?;
    init(tx, id)
}

/// Bind an external delivery to the exact sealed rows used for its credentials
/// and masking rules. Never derive a public identifier from plaintext values.
pub fn sealed_revision(tx: &Transaction<'_>) -> rusqlite::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    let mut query =
        tx.prepare_cached("SELECT name,key_id,sealed FROM secrets_values ORDER BY name")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        for i in 0..3 {
            let data = row
                .get_ref(i)?
                .as_bytes()
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            digest.update((data.len() as u64).to_be_bytes());
            digest.update(data);
        }
    }
    Ok(digest.finalize().into())
}
