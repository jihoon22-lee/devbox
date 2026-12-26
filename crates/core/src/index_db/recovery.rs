//! Recovery is confined to the disposable index. Never apply it to a migration database.
use crate::{CoreError, io_err, permissions};
use rusqlite::{Connection, ErrorCode, config::DbConfig};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};

pub(super) fn damaged(error: &CoreError) -> bool {
    matches!(error, CoreError::Db(e) if matches!(e.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)))
}

fn eligible(path: &Path) -> bool {
    path.file_name().is_some_and(|s| s == "index.db")
        && path.symlink_metadata().is_ok_and(|m| m.is_file())
}

fn marker(path: &Path) -> PathBuf {
    path.with_file_name("index.db.rebuild")
}

fn token(path: &Path) -> io::Result<String> {
    let m = path.symlink_metadata()?;
    Ok(format!("devbox-index-v1 {} {}", m.dev(), m.ino()))
}

pub(super) fn mark(path: &Path, error: &CoreError) {
    if damaged(error)
        && eligible(path)
        && let Ok(id) = token(path)
        && let Ok(mut file) = permissions::reserve(&marker(path))
    {
        let _ = file.write_all(id.as_bytes()).and_then(|_| file.sync_all());
    }
}

pub(super) fn marked(path: &Path) -> bool {
    let request = marker(path);
    request
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 80)
        && token(path).is_ok_and(|id| fs::read_to_string(request).is_ok_and(|s| s == id))
}

// A torn WAL header may be silently ignored by SQLite. Treat an unreadable
// index WAL the same way, but propagate unrelated I/O errors.
fn invalid_wal(path: &Path) -> io::Result<bool> {
    let wal = path.with_file_name("index.db-wal");
    match wal.symlink_metadata() {
        Ok(m) if !m.is_file() => return Err(io::Error::other("invalid index WAL type")),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
        _ => (),
    }
    let mut file = match File::open(wal) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Ok(true),
        Err(e) => return Err(e),
    };
    let mut header = [0; 4];
    match file.metadata()?.len() {
        0 => Ok(false),
        1..32 => Ok(true),
        _ => {
            file.read_exact(&mut header)?;
            Ok(u32::from_be_bytes(header) & !1 != 0x377f0682)
        }
    }
}

// Ordinary opens sample only three page headers. An all-zero page can be
// unused, so ask SQLite to confirm damage before replacing anything.
fn suspect_page(path: &Path) -> io::Result<bool> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size < 512 {
        return Ok(false);
    }
    let mut field = [0; 2];
    file.read_exact_at(&mut field, 16)?;
    let page = match u16::from_be_bytes(field) {
        1 => 65536,
        n if n >= 512 && n.is_power_of_two() => u64::from(n),
        _ => return Ok(false),
    };
    let pages = size / page;
    if pages < 2 {
        return Ok(false);
    }
    for quarter in 1..=3 {
        let mut sample = [0; 64];
        let offset = pages * quarter / 4 * page;
        file.read_exact_at(&mut sample, offset)?;
        if sample == [0; 64] {
            let mut bytes = vec![0; page as usize];
            file.read_exact_at(&mut bytes, offset)?;
            if bytes.iter().all(|&b| b == 0) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn connect(path: &Path, check: bool) -> Result<Connection, CoreError> {
    let conn = Connection::open(path)?;
    // A rejected last connection must not checkpoint or remove the broken WAL.
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    #[cfg(test)]
    if super::LIMIT_NEW_INDEX.get() && path.metadata().is_ok_and(|m| m.len() == 0) {
        conn.execute_batch("PRAGMA max_page_count=1;")?;
    }
    if check && conn.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))? != "ok"
    {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            None,
        )
        .into());
    }
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000; PRAGMA cache_size=-1024; PRAGMA secure_delete=FAST; CREATE TABLE IF NOT EXISTS index_schema (domain TEXT PRIMARY KEY, version INTEGER NOT NULL);")?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    Ok(conn)
}

pub(super) fn open(path: &Path) -> Result<Connection, CoreError> {
    permissions::prepare_database(path).map_err(io_err("prepare index"))?;
    if !eligible(path) {
        return connect(path, false);
    }
    let requested = marked(path);
    if !requested && !invalid_wal(path).map_err(io_err("inspect index WAL"))? {
        let check = suspect_page(path).map_err(io_err("inspect index pages"))?;
        match connect(path, check) {
            Err(e) if damaged(&e) => (),
            other => return other,
        }
    }
    replace(path)?;
    if requested {
        let _ = fs::remove_file(marker(path));
    }
    let conn = connect(path, false)?;
    tracing::warn!("rebuilt search index");
    Ok(conn)
}

// Allocate, checkpoint and sync a usable replacement first. In particular
// SQLITE_FULL during schema creation must leave all three originals in place.
fn replace(path: &Path) -> Result<(), CoreError> {
    let suffix: String =
        Connection::open_in_memory()?.query_row("SELECT hex(randomblob(12))", [], |r| r.get(0))?;
    let temp = path.with_file_name(format!(".devbox-index-{suffix}.tmp"));
    let file = permissions::reserve(&temp).map_err(io_err("reserve replacement index"))?;
    let result = (|| {
        let fresh = connect(&temp, false)?;
        fresh.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        fresh.close().map_err(|(_, e)| CoreError::Db(e))?;
        file.sync_all().map_err(io_err("sync replacement index"))?;
        install(path, &temp).map_err(io_err("install replacement index"))
    })();
    if result.is_err() {
        // A failed schema creation can leave the private scratch WAL behind.
        for sidecar in ["-wal", "-shm", ""] {
            let _ = fs::remove_file(
                path.with_file_name(format!(".devbox-index-{suffix}.tmp{sidecar}")),
            );
        }
    }
    result
}

fn install(path: &Path, temp: &Path) -> io::Result<()> {
    let mut moved = Vec::new();
    let result = (|| {
        for suffix in ["-wal", "-shm", ""] {
            let source = path.with_file_name(format!("index.db{suffix}"));
            let broken = path.with_file_name(format!("index.db.broken{suffix}"));
            match source.symlink_metadata() {
                Ok(meta) if meta.is_file() => {
                    fs::rename(&source, &broken)?;
                    moved.push((source, broken));
                }
                Ok(_) => return Err(io::Error::other("invalid index file type")),
                Err(e) if e.kind() == ErrorKind::NotFound && !suffix.is_empty() => {
                    if broken.symlink_metadata().is_ok_and(|m| m.is_file()) {
                        fs::remove_file(broken)?;
                    }
                }
                Err(e) => return Err(e),
            }
        }
        fs::rename(temp, path)
    })();
    if result.is_err() {
        for (source, broken) in moved.into_iter().rev() {
            let _ = fs::rename(broken, source);
        }
    }
    result
}
