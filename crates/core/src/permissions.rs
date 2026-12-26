//! Only named, owned files are tightened. Never walk the contents of a directory.
use crate::{Env, OsEnv, Paths};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

// Linux (WSL x86_64 and arm64). O_PATH pins even an unreadable file without
// opening a device or waiting on a pipe. O_NOFOLLOW applies to each component.
const O_PATH: i32 = 0o10000000;
const O_NOFOLLOW: i32 = 0o400000;

fn pinned(path: &Path) -> io::Result<File> {
    let mut parent = File::open(".")?;
    for component in path.components() {
        parent = OpenOptions::new()
            .read(true)
            .custom_flags(O_PATH | O_NOFOLLOW)
            .open(fd_path(&parent).join(component))?;
        if parent.metadata()?.is_symlink() {
            return Err(io::Error::other("symbolic link"));
        }
    }
    Ok(parent)
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn restrict(path: &Path, directory: bool) -> io::Result<()> {
    let mode = if directory { 0o700 } else { 0o600 };
    let current = path.symlink_metadata()?;
    if !current.is_symlink() && current.mode() & 0o777 == mode {
        return Ok(());
    }
    let file = pinned(path)?;
    let meta = file.metadata()?;
    let expected_type = if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    };
    if meta.uid() != OsEnv.uid() || !expected_type {
        return Err(io::Error::other("unexpected file type or owner"));
    }
    // Never grant access that was deliberately withheld.
    let narrowed = meta.mode() & mode;
    if narrowed != meta.mode() & 0o777 {
        fs::set_permissions(fd_path(&file), Permissions::from_mode(narrowed))?;
    }
    Ok(())
}

fn tighten(path: &Path, directory: bool, kind: &'static str) {
    if let Err(error) = restrict(path, directory)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(kind, "private permissions skipped");
    }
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
    tighten(path, false, "database");
    for suffix in ["-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        tighten(Path::new(&name), false, "database sidecar");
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
    tighten(&receipt, false, "backup receipt");
    if receipt.exists()
        && let Ok(file) = pinned(&receipt)
        && file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.uid() == OsEnv.uid())
        && let Some(name) = crate::db::receipt::owned_backup(&fd_path(&file))
    {
        tighten(&paths.backups_dir.join(name), false, "backup");
    }
}
