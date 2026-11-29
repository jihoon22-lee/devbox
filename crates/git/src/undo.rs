//! Undo what changed in a work folder since its last commit, for a removal that takes only what
//! the caller can account for. `dir` is the work folder's top: both start from there. Neither
//! enters a submodule or a nested repository, and ignored files stay for the removal.
use crate::{
    GitError,
    run::{git, git_bytes},
};
use std::path::Path;

/// The index of a large work folder lists one entry per file; past this, nothing is undone, and the
/// submodule check has no answer, so nothing is removed either.
const INDEX_BYTES: usize = 32 * 1024 * 1024;

/// What the index of a work folder says about undoing what changed in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexUndo {
    /// The undo may run.
    Safe,
    /// An entry may hold an edit `git status` does not show, maybe the user's.
    HiddenEdit,
    /// No plain entry: `git restore -- .` would match nothing and fail.
    NoPlainEntry,
}

/// What the index of the work folder `dir` says about undoing what changed in it, entry by entry
/// from `git ls-files -v` (`<tag> <path>`):
/// - an entry marked assume-unchanged (a lowercase tag) may hold an edit `git status` does not
///   show, maybe the user's;
/// - so may a skip-worktree entry (`S`) whose file is in the folder. One whose file is absent holds
///   none: a sparse checkout leaves every entry outside its cone so, and `git worktree add` copies
///   a sparse checkout to the new folder;
/// - with no plain entry (`H`) at all, `git restore -- .` matches nothing and fails.
pub async fn index_undo(dir: &Path) -> Result<IndexUndo, GitError> {
    let listing = git_bytes(dir, &["ls-files", "-v", "-z"], INDEX_BYTES).await?;
    let mut plain = false;
    for entry in listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let (tag, path) = (entry[0], entry.get(2..).unwrap_or_default());
        if tag.is_ascii_lowercase() {
            return Ok(IndexUndo::HiddenEdit);
        }
        if tag == b'S' {
            match std::fs::symlink_metadata(dir.join(listed(path)?)) {
                Ok(_) => return Ok(IndexUndo::HiddenEdit),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => {
                    return Err(crate::run::internal(
                        error,
                        "inspect skipped worktree entry",
                    ));
                }
            }
        }
        plain |= tag == b'H';
    }
    Ok(if plain {
        IndexUndo::Safe
    } else {
        IndexUndo::NoPlainEntry
    })
}

/// Removal can take an empty or entirely sparse worktree, but never one whose index may hide edits.
pub async fn require_visible_changes(dir: &Path) -> Result<(), GitError> {
    match index_undo(dir).await? {
        IndexUndo::HiddenEdit => Err(GitError::WorktreeChangesHidden),
        IndexUndo::Safe | IndexUndo::NoPlainEntry => Ok(()),
    }
}

/// Whether Git refuses to remove the work folder `dir` without force for its submodules, by the
/// check its removal makes: the folder's own Git directory has a `modules` folder, where an
/// initialized submodule's repository lives, or a gitlink in the index has a `.git` in its folder.
/// A gitlink that was never checked out is an empty folder and does not count. Decided from what
/// is on disk, never from Git's message.
pub async fn has_submodules(dir: &Path) -> Result<bool, GitError> {
    let modules = git(
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "modules",
        ],
    )
    .await?;
    match std::fs::metadata(modules.trim_end_matches('\n')) {
        Ok(meta) if meta.is_dir() => return Ok(true),
        Ok(_) => (),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err(GitError::Internal),
    }
    // `<mode> <object> <stage>\t<path>` per entry.
    let index = git_bytes(dir, &["ls-files", "--stage", "-z"], INDEX_BYTES).await?;
    for entry in index
        .split(|byte| *byte == 0)
        .filter(|e| e.starts_with(b"160000 "))
    {
        let tab = entry
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or(GitError::InvalidOutput)?;
        match std::fs::symlink_metadata(dir.join(listed(&entry[tab + 1..])?).join(".git")) {
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err(GitError::Internal),
        }
    }
    Ok(false)
}

/// A path as the index lists it, byte for byte: names need not be UTF-8.
fn listed(bytes: &[u8]) -> Result<&Path, GitError> {
    #[cfg(unix)]
    {
        Ok(Path::new(
            <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes),
        ))
    }
    #[cfg(not(unix))]
    {
        // A lossy conversion could check a different, absent file and allow removal.
        std::str::from_utf8(bytes)
            .map(Path::new)
            .map_err(|_| GitError::InvalidEncoding)
    }
}

/// Puts tracked files and the index back to HEAD: edits, deletions and staged additions are undone.
/// Submodules are not entered, even where `submodule.recurse` says otherwise, so what a submodule
/// holds stays as it is.
pub async fn restore_tracked(dir: &Path) -> Result<(), GitError> {
    git(
        dir,
        &[
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "--no-recurse-submodules",
            "--",
            ".",
        ],
    )
    .await?;
    Ok(())
}

/// Removes untracked files and folders that are not ignored. Without `-x` ignored files stay, and a
/// single `-f` leaves nested repositories alone.
pub async fn clean_untracked(dir: &Path) -> Result<(), GitError> {
    git(dir, &["clean", "-f", "-d"]).await?;
    Ok(())
}
