//! Which files of a folder `agy` would run. It runs them over ACP without asking and cannot be
//! opened without them, so a file missed here is a program that runs unasked.

use crate::adapter::checkout::{Seen, present, seen};
use crate::adapter::found::Found;
use crate::adapter::{Place, TrustFiles};
use std::fs;
use std::io;
use std::path::Path;

/// Shown below the list of files.
pub const NOTE: &str = "Antigravity는 이 폴더의 설정을 빼고 시작할 수 없습니다.";

pub(super) const FOLDERS: [&str; 4] = [".agents", ".agent", "_agents", "_agent"];
const FILES: [&str; 6] = [
    "hooks.json",
    "mcp_config.json",
    "plugins.json",
    "plugins.txt",
    "agents.json",
    "agents.txt",
];
/// What is directly in them counts.
const LISTS: [&str; 2] = ["plugins", "agents"];

pub fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    let home = fs::canonicalize(place.home).unwrap_or_else(|_| place.home.to_owned());
    let tops = tops(place.folder)?;
    let highest = tops
        .iter()
        .copied()
        .min_by_key(|top| top.components().count())
        .unwrap_or(place.folder);
    let mut found = Found::default();
    let levels = place
        .folder
        .ancestors()
        .take_while(|level| level.starts_with(highest));
    // The settings in the user's home are the user's own.
    for level in levels.filter(|level| *level != home) {
        for own in FOLDERS {
            let own = level.join(own);
            if !found.enter(&own)? {
                continue;
            }
            for name in FILES {
                found.file(own.join(name))?;
            }
            for name in LISTS {
                found.entries(&own.join(name))?;
            }
        }
        // It names another folder whose files are run too: that one is not searched, this file is
        // shown.
        let gemini = level.join(".gemini");
        if tops.contains(&level) && found.enter(&gemini)? {
            found.file(gemini.join("config.json"))?;
        }
    }
    Ok(TrustFiles {
        files: found.into_files(),
        without: false,
    })
}

/// Every level the tool may take for the top of what it reads: where its search ends by what can
/// be told, and every level below or above with a marker that cannot be followed from here.
fn tops(folder: &Path) -> io::Result<Vec<&Path>> {
    let mut tops = Vec::new();
    let (mut repo, mut other) = (None, None);
    for level in folder.ancestors() {
        match seen(&level.join(".repo"))? {
            Seen::There => {
                repo = Some(level);
                break;
            }
            Seen::Unsure => tops.push(level),
            Seen::Absent => {}
        }
        if other.is_none() {
            match repository(level)? {
                Seen::There => other = Some(level),
                Seen::Unsure => tops.push(level),
                Seen::Absent => {}
            }
        }
    }
    tops.push(repo.or(other).unwrap_or(folder));
    Ok(tops)
}

/// Whether `level` has a `.jj` folder or a `.git` that git takes for a repository.
fn repository(level: &Path) -> io::Result<Seen> {
    let jj = level.join(".jj");
    let jj = match seen(&jj)? {
        Seen::There if !is_dir(&jj)? => Seen::Absent,
        jj => jj,
    };
    let git = git(&level.join(".git"))?;
    Ok(if jj == Seen::There || git == Seen::There {
        Seen::There
    } else if jj == Seen::Unsure || git == Seen::Unsure {
        Seen::Unsure
    } else {
        Seen::Absent
    })
}

/// A `.git` file, or a folder with `HEAD`, `objects` and `refs`. An empty one is passed by git and
/// by the tool.
fn git(git: &Path) -> io::Result<Seen> {
    let there = seen(git)?;
    if there != Seen::There || !is_dir(git)? {
        return Ok(there);
    }
    let mut all = Seen::There;
    for (name, folder) in [("HEAD", false), ("objects", true), ("refs", true)] {
        let path = git.join(name);
        match seen(&path)? {
            Seen::There if is_dir(&path)? == folder => {}
            Seen::Unsure => all = Seen::Unsure,
            _ => return Ok(Seen::Absent),
        }
    }
    Ok(all)
}

fn is_dir(path: &Path) -> io::Result<bool> {
    Ok(present(fs::metadata(path))?.is_some_and(|meta| meta.is_dir()))
}
