//! Only named, owned files are tightened. Never walk the contents of a directory.
use crate::{Env, OsEnv, Paths};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

fn tighten(path: &Path, directory: bool, kind: &'static str) -> Option<File> {
    let mode = if directory { 0o700 } else { 0o600 };
    let meta = path.symlink_metadata().ok()?;
    let owned_type = if directory {
        meta.is_dir()
    } else {
        meta.is_file() && meta.nlink() == 1
    };
    if meta.uid() != OsEnv.uid() || !owned_type || path.ancestors().any(Path::is_symlink) {
        tracing::warn!(kind, "private permissions skipped");
        return None;
    }
    let open = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NOATIME | libc::O_NONBLOCK)
        .open(path);
    if let Ok(file) = open {
        let narrowed = meta.mode() & mode;
        if narrowed == meta.mode() & 0o777
            || file
                .set_permissions(Permissions::from_mode(narrowed))
                .is_ok()
        {
            return Some(file);
        }
    }
    tracing::warn!(kind, "private permissions skipped");
    None
}

pub(crate) fn directory(path: &Path, kind: &'static str) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    tighten(path, true, kind);
    Ok(())
}

fn database(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let file = Path::new(&name);
        // Closing a second descriptor can release SQLite's process-wide locks.
        if file.symlink_metadata().is_ok_and(|m| m.mode() & 0o177 != 0) {
            tighten(file, false, "database");
        }
    }
}

pub(crate) fn reserve(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

// SQLite's Unix VFS copies the database's mode to new WAL and SHM files.
pub(crate) fn prepare_database(path: &Path) -> io::Result<()> {
    if path == Path::new(":memory:") {
        return Ok(());
    }
    match reserve(path) {
        Ok(_) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    database(path);
    Ok(())
}

pub(crate) fn existing(paths: &Paths) {
    database(&paths.db_path);
    database(&paths.index_db_path);
    let receipt = paths.backups_dir.join(".devbox-backup");
    if let Some(name) =
        tighten(&receipt, false, "backup receipt").and_then(crate::db::receipt::owned_backup)
    {
        tighten(&paths.backups_dir.join(name), false, "backup");
    }
}
