//! Separate from the SQLite backup. A restored database cannot make the
//! same cause look new. Presence alone (even an interrupted write) closes
//! that path. No prompt, profile, branch, user path or credential is copied.
use super::*;
use devbox_core::{Env, OsEnv};
use std::{
    fs::{DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

const DIRECTORY: &str = "automatic-deliveries";

fn open(path: &Path, private: bool) -> io::Result<File> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    let meta = dir.metadata()?;
    let mask = if private { 0o077 } else { 0o022 };
    if meta.uid() != OsEnv.uid() || meta.mode() & mask != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

fn child(dir: &File, name: &str) -> PathBuf {
    Path::new("/proc/self/fd")
        .join(dir.as_raw_fd().to_string())
        .join(name)
}

fn directory(root: &Path) -> io::Result<File> {
    let state = open(root, false)?;
    let path = child(&state, DIRECTORY);
    match DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let dir = open(&path, true)?;
    state.sync_all()?;
    Ok(dir)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    grant: String,
    approval: u32,
    run: String,
    request: String,
    cause: String,
    at_ms: i64,
}

fn name(dir: &File, cause: &str) -> io::Result<PathBuf> {
    let key = cause
        .strip_prefix("auto-")
        .filter(|key| {
            key.len() == 64
                && key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        })
        .ok_or(ErrorKind::InvalidInput)?;
    Ok(child(dir, &format!("{key}.json")))
}

fn recorded(root: &Path, cause: &str) -> io::Result<bool> {
    let dir = directory(root)?;
    match std::fs::symlink_metadata(name(&dir, cause)?) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn issue(root: &Path, entry: Entry) -> io::Result<()> {
    let dir = directory(root)?;
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(name(&dir, &entry.cause)?)?;
    if file.metadata()?.nlink() != 1 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    serde_json::to_writer(&mut file, &entry)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    dir.sync_all()
}

pub(super) async fn duplicate(s: &Services, cause: &str) -> R<bool> {
    let state = s.paths.state_dir.clone();
    let key = cause.to_string();
    tokio::task::spawn_blocking(move || recorded(&state, &key))
        .await
        .internal("read automatic delivery marker")?
        .internal("verify automatic delivery marker")
}

pub(super) async fn reserve(
    s: &Services,
    g: &AutomationGrant,
    cause: String,
    request: Uuid,
) -> R<()> {
    let state = s.paths.state_dir.clone();
    let entry = Entry {
        grant: g.id.clone(),
        approval: 1, // amendments create a different workflow run, never a new allowance on this one
        run: g.run_id.clone(),
        request: request.to_string(),
        cause,
        at_ms: crate::now_ms(),
    };
    tokio::task::spawn_blocking(move || issue(&state, entry))
        .await
        .internal("save automatic delivery marker")?
        .map_err(|_| WorkflowError::Unconfirmed.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    fn entry(cause: &str) -> Entry {
        Entry {
            grant: Uuid::new_v4().to_string(),
            run: Uuid::new_v4().to_string(),
            request: Uuid::new_v4().to_string(),
            approval: 1,
            cause: cause.into(),
            at_ms: 1,
        }
    }
    #[test]
    fn an_empty_or_foreign_receipt_blocks_a_second_call_even_after_restoration() {
        let dir = tempfile::tempdir().expect("state");
        let path = dir.path();
        let cause = cause(&"example").expect("stable");
        assert!(!recorded(path, &cause).expect("empty"));
        issue(path, entry(&cause)).expect("durable");
        let receipt = name(&directory(path).expect("dir"), &cause).expect("name");
        let file = path
            .join(DIRECTORY)
            .join(receipt.file_name().expect("name"));
        let metadata = std::fs::metadata(&file).expect("marker");
        assert_eq!(metadata.mode() & 0o777, 0o600);
        let value = std::fs::read_to_string(&file).expect("entry");
        assert!(!value.contains("example"));
        assert!(issue(path, entry(&cause)).is_err());
        std::fs::write(&file, []).expect("interruption");
        assert!(recorded(path, &cause).expect("recovery"));
        assert!(issue(path, entry(&cause)).is_err());
        assert_eq!(std::fs::metadata(&file).expect("still there").len(), 0);
        assert!(issue(path, entry("../bad")).is_err());
    }
    #[test]
    fn a_replaced_state_directory_cannot_redirect_deliveries() {
        let state = tempfile::tempdir().expect("owned");
        let foreign = tempfile::tempdir().expect("other");
        symlink(foreign.path(), state.path().join(DIRECTORY)).expect("substitution");
        assert!(issue(state.path(), entry(&cause(&"one").expect("cause"))).is_err());
        assert!(
            foreign
                .path()
                .read_dir()
                .expect("unchanged")
                .next()
                .is_none()
        );
    }
}
