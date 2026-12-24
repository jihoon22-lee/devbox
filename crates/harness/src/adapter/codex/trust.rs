//! Which settings files of a folder Codex would run or take permissions from. Found by the
//! layout of the folders alone: git is not called.

use crate::adapter::{Place, TrustFiles};
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

pub(super) fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    let user = (place.var)("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map_or_else(|| place.home.join(".codex"), PathBuf::from);
    let user = fs::canonicalize(&user).unwrap_or(user);
    let root = repository_root(place.folder)?;
    let folders: Vec<&Path> = match root {
        Some(root) => place
            .folder
            .ancestors()
            .take_while(|folder| folder.starts_with(root))
            .collect(),
        None => vec![place.folder],
    };
    let main = match root {
        Some(root) => main_checkout(root)?.map(|main| (root, main)),
        None => None,
    };
    let mut found = BTreeSet::new();
    for folder in folders {
        let own = in_folder(folder, &user, true)?;
        // Trusting a folder of a linked worktree runs the hooks of the same folder in the main
        // checkout. A folder without files is not trusted, so those do not run there.
        if let (false, Some((root, main))) = (own.is_empty(), &main)
            && let Ok(below) = folder.strip_prefix(root)
        {
            found.extend(in_folder(&main.join(below), &user, false)?);
        }
        found.extend(own);
    }
    Ok(TrustFiles {
        files: found.into_iter().collect(),
        without: true,
        note: None,
    })
}

/// The settings files of one folder. The user's own `.codex` is not one of them.
fn in_folder(folder: &Path, user: &Path, rules: bool) -> io::Result<Vec<PathBuf>> {
    let codex = folder.join(".codex");
    let mut found = Vec::new();
    if fs::canonicalize(&codex).is_ok_and(|real| real == user) {
        return Ok(found);
    }
    for name in ["config.toml", "hooks.json"] {
        let file = codex.join(name);
        if is_file(&file)? {
            found.push(file);
        }
    }
    if rules && let Some(entries) = present(fs::read_dir(codex.join("rules")))? {
        for entry in entries {
            let file = entry?.path();
            if file
                .extension()
                .is_some_and(|extension| extension == "rules")
                && is_file(&file)?
            {
                found.push(file);
            }
        }
    }
    Ok(found)
}

/// `None` for what is not there.
fn present<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn is_file(path: &Path) -> io::Result<bool> {
    Ok(present(fs::metadata(path))?.is_some_and(|meta| meta.is_file()))
}

/// The first folder upwards with a `.git` file, or a `.git` folder that holds `HEAD`. An empty
/// `.git` is what a cut off sandboxed command leaves behind.
fn repository_root(folder: &Path) -> io::Result<Option<&Path>> {
    for folder in folder.ancestors() {
        let git = folder.join(".git");
        if is_file(&git)? || is_file(&git.join("HEAD"))? {
            return Ok(Some(folder));
        }
    }
    Ok(None)
}

/// Where the `.git` file of a folder points.
fn pointed(folder: &Path) -> io::Result<Option<PathBuf>> {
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
fn main_checkout(root: &Path) -> io::Result<Option<PathBuf>> {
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
