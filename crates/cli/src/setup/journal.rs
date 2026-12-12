//! A failed or interrupted publication must not make the next launch look current.
//! Only an acknowledged daemon restart consumes the marker. A warm launch does no writes.
use super::{MARKER, uninstall::owned::OwnedFile};
use devbox_daemon::env_file::{publish, publish_with, safe_dir};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

pub(super) struct Journal {
    directory: File,
    path: PathBuf,
    pending: Option<OwnedFile>,
}

impl Drop for Journal {
    fn drop(&mut self) {
        // Explicitly release the flock even while a concurrent fork still has the
        // same open file description until exec.
        let _ = self.directory.unlock();
    }
}

impl Journal {
    pub(super) fn open(directory: &Path) -> io::Result<Self> {
        safe_dir(directory)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(directory)?;
        file.try_lock().map_err(io::Error::from)?;
        let path = directory.join(".setup-pending");
        let mut journal = Self {
            directory: file,
            path,
            pending: None,
        };
        journal.pending = match Self::read(&journal.path) {
            Ok(marker) => Some(marker),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok(journal)
    }

    fn read(path: &Path) -> io::Result<OwnedFile> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let metadata = file.metadata()?;
        let mut body = Vec::new();
        if metadata.is_file() {
            file.take(MARKER.len() as u64 + 1).read_to_end(&mut body)?;
        }
        if body != MARKER.as_bytes() {
            return Err(io::Error::other("refusing foreign setup marker"));
        }
        OwnedFile::new(path.to_owned(), &metadata).map_err(io::Error::other)
    }

    pub(super) fn changed(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn write(&mut self, path: &Path, body: &str, managed: bool) -> Result<(), String> {
        publish_with(path, body, managed, || {
            if self.pending.is_none() {
                publish(&self.path, MARKER, true)?;
                self.directory.sync_all()?;
                self.pending = Some(Self::read(&self.path)?);
            }
            Ok(())
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    }

    pub(super) fn finish(&mut self) -> Result<(), String> {
        if let Some(marker) = self.pending.take() {
            marker.remove().map_err(|e| e.to_string())?;
            self.directory.sync_all().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_childs_copy_of_descriptor_does_not_keep_setup_locked() {
        let home = tempfile::tempdir().expect("owned config directory");
        let dir = home.path();
        let first = Journal::open(dir).expect("acquire setup lock");
        // fork duplicates open file descriptions until the child's exec/exit.
        let _copy = first
            .directory
            .try_clone()
            .expect("copy inherited descriptor");
        assert!(Journal::open(dir).is_err());
        drop(first);
        assert!(Journal::open(dir).is_ok());
    }

    #[test]
    fn foreign_markers_and_links_cannot_be_consumed() {
        let home = tempfile::tempdir().expect("owned config directory");
        let dir = home.path();
        let marker = dir.join(".setup-pending");
        std::fs::write(&marker, "not managed").expect("write foreign marker");
        assert!(Journal::open(dir).is_err());
        assert_eq!(
            std::fs::read_to_string(&marker).expect("preserved marker contents"),
            "not managed"
        );
        let target = dir.join("target");
        std::fs::rename(&marker, &target).expect("rename marker target");
        std::os::unix::fs::symlink(&target, &marker).expect("create marker symlink");
        assert!(Journal::open(dir).is_err());
        assert!(marker.is_symlink());
    }
}
