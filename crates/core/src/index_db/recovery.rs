//! Only the disposable index can be replaced. A missing main file means
//! rotation stopped before installation, so no live sidecar can be reused.
use crate::{CoreError, io_err, permissions};
use rusqlite::{Connection, ErrorCode, config::DbConfig};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const SCHEMA: &str =
    "CREATE TABLE IF NOT EXISTS index_schema (domain TEXT PRIMARY KEY, version INTEGER NOT NULL);";

pub(super) fn damaged(error: &CoreError) -> bool {
    matches!(error, CoreError::Db(e) if matches!(e.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)))
}

pub(super) fn mark(path: &Path, error: &CoreError) {
    if damaged(error) && path.file_name().is_some_and(|s| s == "index.db") {
        let _ = permissions::reserve(&path.with_file_name("index.db.rebuild"));
    }
}

pub(super) fn marked(path: &Path) -> bool {
    path.with_file_name("index.db.rebuild").exists()
}

fn invalid_wal(path: &Path) -> io::Result<bool> {
    match inspect_wal(&path.with_file_name("index.db-wal")) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => Ok(true),
        result => result,
    }
}

fn inspect_wal(path: &Path) -> io::Result<bool> {
    if !path.symlink_metadata()?.is_file() {
        return Ok(true);
    }
    let mut wal = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !wal.metadata()?.is_file() {
        return Ok(true);
    }
    let mut header = [0; 32];
    Ok(match wal.read(&mut header)? {
        0 => false,
        32 => !matches!(header, [0x37, 0x7f, 0x06, 0x82 | 0x83, ..]),
        _ => true,
    })
}

fn connect(path: &Path) -> Result<Connection, CoreError> {
    permissions::prepare_database(path).map_err(io_err("prepare index"))?;
    let conn = Connection::open(path)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000; PRAGMA cache_size=-1024; PRAGMA secure_delete=FAST;")?;
    conn.execute_batch(SCHEMA)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    Ok(conn)
}

pub(super) fn open(path: &Path) -> Result<Connection, CoreError> {
    if path.file_name().is_none_or(|s| s != "index.db") {
        return connect(path);
    }
    let dir = path.parent().expect("index.db has a parent");
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            for name in ["index.db-wal", "index.db-shm"] {
                remove(&dir.join(name)).map_err(io_err("discard stale index sidecar"))?;
            }
        }
        Err(e) => return Err(io_err("inspect index")(e)),
        Ok(m) => {
            if m.is_file()
                && m.nlink() == 1
                && !marked(path)
                && !invalid_wal(path).map_err(io_err("inspect index WAL"))?
            {
                match connect(path) {
                    Err(e) if damaged(&e) => (),
                    other => return other,
                }
            }
            replace(dir)?;
            tracing::warn!("rebuilt search index");
        }
    }
    let conn = connect(path)?;
    let _ = fs::remove_file(dir.join("index.db.rebuild"));
    Ok(conn)
}

fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

struct Stage {
    path: PathBuf,
    file: File,
}

impl Stage {
    fn reserve(dir: &Path) -> io::Result<Self> {
        let pid = std::process::id();
        let mut sequence = 0_u64;
        loop {
            let path = dir.join(format!(".devbox-index-{pid}-{sequence}.tmp"));
            match permissions::reserve(&path) {
                Ok(file) => return Ok(Self { path, file }),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => sequence += 1,
                Err(e) => return Err(e),
            }
        }
    }

    fn owned(&self) -> bool {
        let Ok(original) = self.file.metadata() else {
            return false;
        };
        self.path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.dev() == original.dev() && m.ino() == original.ino())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if self.owned() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn replace(dir: &Path) -> Result<(), CoreError> {
    // Materialize the schema before moving anything, so SQLITE_FULL leaves
    // the whole old set in place. The first rename is the recovery boundary.
    let temp = Stage::reserve(dir).map_err(io_err("reserve replacement index"))?;
    Connection::open(&temp.path).and_then(|fresh| {
        #[cfg(test)]
        if super::LIMIT_NEW_INDEX.get() {
            fresh.execute_batch("PRAGMA max_page_count=1;")?;
        }
        fresh.execute_batch(SCHEMA)
    })?;
    let folder = File::open(dir).map_err(io_err("open index folder"))?;
    for suffix in ["", "-wal", "-shm"] {
        let source = dir.join(format!("index.db{suffix}"));
        let broken = dir.join(format!("index.db.broken{suffix}"));
        match fs::rename(source, &broken) {
            Err(e) if !suffix.is_empty() && e.kind() == ErrorKind::NotFound => remove(&broken),
            result => result,
        }
        .map_err(io_err("set aside damaged index"))?;
        folder.sync_all().map_err(io_err("sync index folder"))?;
    }
    if !temp.owned() {
        return Err(CoreError::DbInput("replacement index changed".into()));
    }
    fs::rename(&temp.path, dir.join("index.db"))
        .and_then(|_| folder.sync_all())
        .map_err(io_err("install replacement index"))
}

#[test]
fn cleanup_only_removes_the_reserved_stage() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let stage = Stage::reserve(dir.path())?;
    let path = stage.path.clone();
    fs::remove_file(&path)?;
    fs::write(&path, "replacement")?;
    drop(stage);
    assert_eq!(fs::read(&path)?, b"replacement");
    let owned = Stage::reserve(dir.path())?;
    let other = owned.path.clone();
    drop(owned);
    assert!(!other.exists());
    Ok(())
}
