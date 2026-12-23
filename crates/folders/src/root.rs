//! The held folder, and the only ways anything below it is opened.
use crate::{FoldersError, Result};
use devbox_protocol::Fail;
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, Stat, fstat, openat2};
use rustix::io::Errno;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

fn no_links() -> ResolveFlags {
    ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS
}

/// Holds the folder at `path` without the right to read it; no link anywhere in the path.
fn hold(path: &Path) -> rustix::io::Result<(OwnedFd, Stat)> {
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let fd = openat2(CWD, path, flags, Mode::empty(), no_links())?;
    let stat = fstat(&fd)?;
    Ok((fd, stat))
}

pub(crate) struct Root {
    pub path: PathBuf,
    fd: OwnedFd,
    dev: u64,
    ino: u64,
}

impl Root {
    pub fn open(path: PathBuf) -> Result<Self> {
        match hold(&path) {
            Ok((fd, stat)) => Ok(Self {
                path,
                fd,
                dev: stat.st_dev,
                ino: stat.st_ino,
            }),
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::ACCESS | Errno::PERM) => {
                Err(gone(&path))
            }
            Err(error) => Err(Fail::Internal(format!("open a viewed folder: {error}"))),
        }
    }

    pub fn same(&self, other: &Root) -> bool {
        (&self.path, self.dev, self.ino) == (&other.path, other.dev, other.ino)
    }

    /// Refuses once the path no longer leads to the held folder. The held descriptor keeps the
    /// inode from being given to another folder.
    pub fn still_there(&self) -> Result<()> {
        if self.same(&Self::open(self.path.clone())?) {
            Ok(())
        } else {
            Err(gone(&self.path))
        }
    }

    /// Opens `relative` (`""` is the folder itself) beneath the held descriptor, through no link.
    pub fn below(&self, relative: &str, flags: OFlags) -> Result<OwnedFd> {
        let relative = if relative.is_empty() { "." } else { relative };
        openat2(
            &self.fd,
            relative,
            flags | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | no_links(),
        )
        .map_err(|error| match error {
            Errno::NOENT
            | Errno::NOTDIR
            | Errno::LOOP
            | Errno::XDEV
            | Errno::NAMETOOLONG
            | Errno::ACCESS
            | Errno::PERM
            // A socket or a device without a driver.
            | Errno::NXIO
            | Errno::NODEV => FoldersError::EntryNotFound.into(),
            error => Fail::Internal(format!("open below a viewed folder: {error}")),
        })
    }

    /// Whether the folder or one above it, on the same file system, has a `.git`. Git is not run.
    pub fn in_git(&self) -> bool {
        self.path
            .ancestors()
            .take_while(|dir| std::fs::symlink_metadata(dir).is_ok_and(|m| m.dev() == self.dev))
            .any(|dir| std::fs::symlink_metadata(dir.join(".git")).is_ok())
    }
}

fn gone(path: &Path) -> Fail<FoldersError> {
    FoldersError::Gone {
        path: path.to_string_lossy().into_owned(),
    }
    .into()
}

/// The private folders, both as written and with their own links resolved.
pub(crate) struct Private(Vec<PathBuf>);

impl Private {
    pub fn resolve(written: &[PathBuf]) -> Self {
        let resolved = written.iter().filter_map(|p| std::fs::canonicalize(p).ok());
        Self(written.iter().cloned().chain(resolved).collect())
    }

    /// `path` has no symbolic link in it.
    pub fn contains(&self, path: &Path) -> bool {
        self.0.iter().any(|dir| path.starts_with(dir))
    }
}

/// Refuses a path that is not plain names below the folder, then one the view does not show.
pub(crate) fn check(root: &Root, private: &Private, relative: &str) -> Result<()> {
    if relative.is_empty() {
        return Ok(());
    }
    let plain = |part: &str| !matches!(part, "" | "." | "..") && !part.contains('\0');
    if !relative.split('/').all(plain) {
        return Err(FoldersError::InvalidInput.into());
    }
    if relative.split('/').any(|part| part == ".git") || private.contains(&root.path.join(relative))
    {
        return Err(FoldersError::EntryNotFound.into());
    }
    Ok(())
}
