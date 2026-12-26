//! Which settings files of a folder Codex would run or take permissions from. Found by the
//! layout of the folders alone: git is not called.

use crate::adapter::checkout::{is_file, main_checkout, present, repository_root};
use crate::adapter::{Place, TrustFiles};
use std::collections::BTreeSet;
use std::fs;
use std::io;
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
        ask_each_time: false,
        unresolved: Vec::new(),
        files: found.into_iter().collect(),
        asks: false,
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
