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
    /// Each folder on the way to one that is there, as far up as the root, with the names from
    /// it to that path. They know a path that is gone or is a link, through any way to a parent.
    above: Vec<((u64, u64), PathBuf)>,
}

impl Private {
    pub fn resolve(written: &[PathBuf]) -> Self {
        let resolved = written.iter().filter_map(|p| std::fs::canonicalize(p).ok());
        let paths: Vec<PathBuf> = written.iter().cloned().chain(resolved).collect();
        let above = paths.iter().flat_map(|path| {
            path.ancestors().skip(1).filter_map(move |folder| {
                Some((
                    identity(folder)?,
                    path.strip_prefix(folder).ok()?.to_path_buf(),
                ))
            })
        });
        Self {
            identities: written.iter().filter_map(|p| identity(p)).collect(),
            above: above.collect(),
            paths,
        }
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

    /// Whether what has this identity, or `rest` below it, is private or in a private folder.
    fn covers(&self, at: (u64, u64), rest: &str) -> bool {
        self.identities.contains(&at)
            || self
                .above
                .iter()
                .any(|(folder, below)| *folder == at && Path::new(rest).starts_with(below))
    }

    /// Whether `rest` below the folder with this identity has something private in it.
    fn has_below(&self, at: (u64, u64), rest: &str) -> bool {
        self.above
            .iter()
            .any(|(folder, below)| *folder == at && below.starts_with(rest))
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
    test(private, (root.dev, root.ino), relative, false)?;
    // Every step on the way down from the held folder.
    for step in steps(relative) {
        let found = identity_of(&root.below(step, OFlags::PATH)?)?;
        test(private, found, after(relative, step), false)?;
    }
    Ok(())
}

/// `check` for a name Git gave, which may be gone from disk or be a link: every step on its way
/// that is still there is tested.
pub(crate) fn check_listed(root: &Root, private: &Private, relative: &str) -> Result<()> {
    listed(root, private, relative, false)
}

/// `check_listed` for the path Git is asked about. Git answers for all that is below a folder, so
/// one that holds something private is refused too.
pub(crate) fn check_patched(root: &Root, private: &Private, relative: &str) -> Result<()> {
    listed(root, private, relative, true)
}

fn listed(root: &Root, private: &Private, relative: &str, whole: bool) -> Result<()> {
    check_name(root, private, relative)?;
    let path = root.path.join(relative);
    if whole && private.paths.iter().any(|dir| dir.starts_with(&path)) {
        return Err(FoldersError::EntryNotFound.into());
    }
    test(private, (root.dev, root.ino), relative, whole)?;
    for step in steps(relative) {
        match root.below(step, OFlags::PATH | OFlags::NOFOLLOW) {
            Ok(found) => test(private, identity_of(&found)?, after(relative, step), whole)?,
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

/// The names of `relative` after `step`.
fn after<'a>(relative: &'a str, step: &str) -> &'a str {
    relative[step.len()..].trim_start_matches('/')
}

fn identity_of(step: &OwnedFd) -> Result<(u64, u64)> {
    let stat = fstat(step).map_err(|e| Fail::Internal(format!("stat a viewed path: {e}")))?;
    Ok((stat.st_dev, stat.st_ino))
}

fn test(private: &Private, at: (u64, u64), rest: &str, whole: bool) -> Result<()> {
    if private.covers(at, rest) || (whole && private.has_below(at, rest)) {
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

    /// The same for Git's names and for the path of a patch, which CI has no second mount for.
    #[test]
    fn listed_and_patched_paths_are_known_by_identity() {
        let dir = tempfile::tempdir().expect("fixture");
        let root = dir.path().canonicalize().expect("fixture");
        std::fs::create_dir_all(root.join("holder/private")).expect("fixture folder");
        std::fs::create_dir_all(root.join("holder/other")).expect("fixture folder");
        let mut private =
            Private::resolve(&[root.join("holder/private"), root.join("holder/gone")]);
        private.paths.clear();
        let held = Root::open(root).expect("fixture");
        let refused =
            |answer: Result<()>| matches!(answer, Err(Fail::Domain(FoldersError::EntryNotFound)));
        for path in [
            "holder/private",
            "holder/private/below/gone",
            "holder/gone/file",
        ] {
            assert!(refused(check_listed(&held, &private, path)), "{path}");
        }
        assert!(check_listed(&held, &private, "holder").is_ok());
        assert!(refused(check_patched(&held, &private, "holder")));
        assert!(check_listed(&held, &private, "holder/other").is_ok());
        assert!(check_patched(&held, &private, "holder/other").is_ok());
    }
}
