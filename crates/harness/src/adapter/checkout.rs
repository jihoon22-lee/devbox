//! What the adapters read of a folder's layout on disk. Git is not called.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

/// As many as the kernel follows.
const MAX_LINKS: usize = 40;

/// What another process would find under a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    Absent,
    There,
    /// A link on the way leads nowhere from here, or through `/proc`, where the same link means
    /// something else to each process.
    Unsure,
}

pub(super) fn seen(path: &Path) -> io::Result<Seen> {
    Ok(follow(path)?.0)
}

/// Whether the way to `path` passes through `/proc`.
pub(super) fn through_proc(path: &Path) -> io::Result<bool> {
    Ok(follow(path)?.1)
}

/// Goes along an absolute path one link at a time: [`Seen`], and whether `/proc` was on the way.
fn follow(path: &Path) -> io::Result<(Seen, bool)> {
    let names = |path: &Path, linked: bool| -> Vec<(OsString, bool)> {
        path.components()
            .filter(|part| matches!(part, Component::Normal(_) | Component::ParentDir))
            .map(|part| (part.as_os_str().to_owned(), linked))
            .collect()
    };
    // The names still to go, each with whether a link spelled it.
    let mut rest = VecDeque::from(names(path, false));
    let mut at = PathBuf::from("/");
    let (mut links, mut proc) = (0, false);
    while let Some((name, linked)) = rest.pop_front() {
        if name == ".." {
            // No link is left in `at`, so this is the folder above.
            at.pop();
            continue;
        }
        at.push(name);
        if at.starts_with("/proc") {
            proc = true;
            if links > 0 {
                return Ok((Seen::Unsure, proc));
            }
        }
        let meta = match present(fs::symlink_metadata(&at)) {
            Ok(meta) => meta,
            // Another user's process: what is below it is not ours to read.
            Err(_) if proc => return Ok((Seen::Unsure, proc)),
            Err(error) => return Err(error),
        };
        let Some(meta) = meta else {
            let nowhere = if linked { Seen::Unsure } else { Seen::Absent };
            return Ok((nowhere, proc));
        };
        if meta.is_symlink() {
            links += 1;
            if links > MAX_LINKS {
                return Err(io::Error::other("too many links"));
            }
            let target = match fs::read_link(&at) {
                Ok(target) => target,
                Err(_) if proc => return Ok((Seen::Unsure, proc)),
                Err(error) => return Err(error),
            };
            at.pop();
            if target.is_absolute() {
                at = PathBuf::from("/");
            }
            for name in names(&target, true).into_iter().rev() {
                rest.push_front(name);
            }
        }
    }
    Ok((Seen::There, proc))
}

/// `None` for what is not there.
pub(super) fn present<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn is_file(path: &Path) -> io::Result<bool> {
    Ok(present(fs::metadata(path))?.is_some_and(|meta| meta.is_file()))
}

/// The first folder upwards with a `.git` file, or a `.git` folder that holds `HEAD`. An empty
/// `.git` is what a cut off sandboxed command leaves behind.
pub(super) fn repository_root(folder: &Path) -> io::Result<Option<&Path>> {
    for folder in folder.ancestors() {
        let git = folder.join(".git");
        if is_file(&git)? || is_file(&git.join("HEAD"))? {
            return Ok(Some(folder));
        }
    }
    Ok(None)
}

/// Where the `.git` file of a folder points.
pub(super) fn pointed(folder: &Path) -> io::Result<Option<PathBuf>> {
    let git = folder.join(".git");
    if !is_file(&git)? {
        return Ok(None);
    }
    let text = fs::read_to_string(&git)?;
    let target = text.trim().strip_prefix("gitdir:");
    Ok(target.map(|target| folder.join(target.trim())))
}

/// The main checkout of a linked worktree: the folder above the common git folder whose `.git`
/// is that folder or points at it. A bare repository has none.
pub(super) fn main_checkout(root: &Path) -> io::Result<Option<PathBuf>> {
    let Some(gitdir) = pointed(root)? else {
        return Ok(None);
    };
    // A submodule has no `commondir`.
    let Some(common) = present(fs::read_to_string(gitdir.join("commondir")))? else {
        return Ok(None);
    };
    let Some(common) = present(fs::canonicalize(gitdir.join(common.trim())))? else {
        return Ok(None);
    };
    let Some(parent) = common.parent() else {
        return Ok(None);
    };
    let marker = pointed(parent)?.unwrap_or_else(|| parent.join(".git"));
    let same = present(fs::canonicalize(marker))?.is_some_and(|marker| marker == common);
    Ok(same.then(|| parent.to_owned()))
}
