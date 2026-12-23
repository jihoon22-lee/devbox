//! The held folder, and the only ways anything below it is opened.
use crate::{FoldersError, Result};
use devbox_protocol::Fail;
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, Stat, fstat, openat2};
use rustix::io::Errno;
use std::fs::File;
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

    /// The held folder once more, readable, for those that read it on their own.
    pub fn readable(&self) -> Result<File> {
        Ok(self.below("", OFlags::RDONLY | OFlags::DIRECTORY)?.into())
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
            // A socket or a device without a driver.
            | Errno::NXIO
            | Errno::NODEV => FoldersError::EntryNotFound.into(),
            Errno::ACCESS | Errno::PERM => FoldersError::NoPermission.into(),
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

/// The private folders and files, recognised by path and by what they are: a second mount
/// (WSL has the root at `/mnt/wslg/distro` too), another case on a Windows drive or a hard link
/// is another path to the same device and inode. Looked up per call, as one may be made later.
pub(crate) struct Private {
    /// Both as written and with their own links resolved.
    paths: Vec<PathBuf>,
    /// Those that are there now.
    identities: Vec<(u64, u64)>,
    /// The folders that hold one, as far up as the root.
    above: Vec<(u64, u64)>,
}

impl Private {
    pub fn resolve(written: &[PathBuf]) -> Self {
        let resolved = written.iter().filter_map(|p| std::fs::canonicalize(p).ok());
        let paths: Vec<PathBuf> = written.iter().cloned().chain(resolved).collect();
        let above = paths.iter().flat_map(|p| p.ancestors().skip(1));
        Self {
            identities: written.iter().filter_map(|p| identity(p)).collect(),
            above: above.filter_map(identity).collect(),
            paths,
        }
    }

    /// Whether the folder at `path` holds something private, for Git, which answers for all
    /// that is below a folder it is given.
    pub fn inside(&self, path: &Path) -> bool {
        self.paths.iter().any(|private| private.starts_with(path))
            || std::fs::symlink_metadata(path)
                .is_ok_and(|m| m.is_dir() && self.above.contains(&(m.dev(), m.ino())))
    }

    /// Whether `path`, which has no symbolic link in it, is private or in a private folder.
    pub fn holds(&self, path: &Path) -> bool {
        self.named(path)
            || path
                .ancestors()
                .any(|at| identity(at).is_some_and(|(dev, ino)| self.is(dev, ino)))
    }

    /// By path text alone.
    pub fn named(&self, path: &Path) -> bool {
        self.paths.iter().any(|dir| path.starts_with(dir))
    }

    pub fn is(&self, dev: u64, ino: u64) -> bool {
        self.identities.contains(&(dev, ino))
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

/// Git's folder, also as a case-insensitive drive or its short name would answer to it.
pub(crate) fn is_git(name: &str) -> bool {
    name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case("git~1")
}

/// Refuses a path that is not plain names below the folder, then one the view does not show.
pub(crate) fn check(root: &Root, private: &Private, relative: &str) -> Result<()> {
    if relative.is_empty() {
        return Ok(());
    }
    check_name(root, private, relative)?;
    // Every step on the way down from the held folder.
    for step in steps(relative) {
        check_step(private, &root.below(step, OFlags::PATH)?)?;
    }
    Ok(())
}

/// `check` for a name Git gave, which may be gone from disk or be a link: every step on its way
/// that is still there is tested.
pub(crate) fn check_listed(root: &Root, private: &Private, relative: &str) -> Result<()> {
    check_name(root, private, relative)?;
    for step in steps(relative) {
        match root.below(step, OFlags::PATH | OFlags::NOFOLLOW) {
            Ok(step) => check_step(private, &step)?,
            // Missing, below a file or a link, or in a folder that may not be searched.
            Err(Fail::Domain(_)) => break,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// By the text of the path alone.
fn check_name(root: &Root, private: &Private, relative: &str) -> Result<()> {
    let plain = |part: &str| !matches!(part, "" | "." | "..") && !part.contains('\0');
    if !relative.split('/').all(plain) {
        return Err(FoldersError::InvalidInput.into());
    }
    if relative.split('/').any(is_git) || private.named(&root.path.join(relative)) {
        return Err(FoldersError::EntryNotFound.into());
    }
    Ok(())
}

/// `a`, `a/b` and `a/b/c` of `a/b/c`.
fn steps(relative: &str) -> impl Iterator<Item = &str> {
    let ends = relative.match_indices('/').map(|(at, _)| at);
    ends.chain([relative.len()]).map(|end| &relative[..end])
}

fn check_step(private: &Private, step: &OwnedFd) -> Result<()> {
    let stat = fstat(step).map_err(|e| Fail::Internal(format!("stat a viewed path: {e}")))?;
    if private.is(stat.st_dev, stat.st_ino) {
        return Err(FoldersError::EntryNotFound.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a mount no folder has a second path, so the written paths are left out here.
    #[test]
    fn a_folder_below_a_private_identity_is_private() {
        let dir = tempfile::tempdir().expect("fixture");
        let root = dir.path().canonicalize().expect("fixture");
        let below = root.join("private/below");
        std::fs::create_dir_all(&below).expect("fixture folder");
        let mut private = Private::resolve(&[root.join("private")]);
        private.paths.clear();
        assert!(private.holds(&root.join("private")));
        assert!(private.holds(&below));
        assert!(!private.holds(&root));
        let held = Root::open(root).expect("fixture");
        assert!(matches!(
            check(&held, &private, "private/below"),
            Err(Fail::Domain(FoldersError::EntryNotFound))
        ));
    }
}
