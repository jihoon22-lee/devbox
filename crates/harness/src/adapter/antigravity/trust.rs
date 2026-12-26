//! Which files of a folder `agy` would run. It runs them over ACP without asking and cannot be
//! opened without them, so a file missed here is a program that runs unasked.

use crate::adapter::checkout::{Seen, present, seen, small_file};
use crate::adapter::found::Found;
use crate::adapter::{Place, TrustFiles};
use std::fs;
use std::io;
use std::path::Path;

/// Shown below the list of files.
pub(super) const NOTE: &str = "Antigravity는 이 폴더의 설정을 빼고 시작할 수 없습니다.";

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
    let files = found.into_files();
    Ok(TrustFiles {
        unresolved: Vec::new(),
        ask_each_time: false,
        asks: false,
        without: false,
        note: (!files.is_empty()).then(|| NOTE.to_owned()),
        files,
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

/// A `.git` file, or a whole `.git` folder. An empty one and one without `HEAD` are passed by git
/// and by the tool. One with a `HEAD` that is not surely whole may end the tool's search, so it
/// ends ours no more than a link that cannot be followed.
fn git(git: &Path) -> io::Result<Seen> {
    let there = seen(git)?;
    if there != Seen::There || !is_dir(git)? {
        return Ok(there);
    }
    let head = git.join("HEAD");
    if seen(&head)? == Seen::Absent {
        return Ok(Seen::Absent);
    }
    let folder = |name: &str| -> io::Result<bool> {
        let path = git.join(name);
        Ok(seen(&path)? == Seen::There && is_dir(&path)?)
    };
    let whole = folder("objects")?
        && folder("refs")?
        && seen(&git.join("commondir"))? == Seen::Absent
        && plain_head(&head)?;
    Ok(if whole { Seen::There } else { Seen::Unsure })
}

/// A branch or a commit. What cannot be read is not one.
fn plain_head(head: &Path) -> io::Result<bool> {
    if seen(head)? != Seen::There {
        return Ok(false);
    }
    let Ok(Some(bytes)) = small_file(head) else {
        return Ok(false);
    };
    let text = bytes.trim_ascii();
    Ok(text.starts_with(b"ref: refs/")
        || matches!(text.len(), 40 | 64) && text.iter().all(u8::is_ascii_hexdigit))
}

fn is_dir(path: &Path) -> io::Result<bool> {
    Ok(present(fs::metadata(path))?.is_some_and(|meta| meta.is_dir()))
}
