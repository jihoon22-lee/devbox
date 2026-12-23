//! What the adapters read of a folder's layout on disk. Git is not called.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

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
