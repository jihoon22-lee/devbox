//! Which files of a folder Pi asks to trust in a terminal. With `--mode rpc` it does not ask, so
//! Devbox does, and a file missed here is a program that runs unasked. Found by the layout of the
//! folders alone: git is not called.

use crate::adapter::checkout::{repository_root, through_proc};
use crate::adapter::rpc::folder::found;
use crate::adapter::{Place, TrustFiles};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

/// In the work folder alone: one by one, since each of them is read or run.
const EACH: [&str; 5] = [
    ".pi/settings.json",
    ".pi/mcp.json",
    ".pi/extensions",
    ".pi/SYSTEM.md",
    ".pi/APPEND_SYSTEM.md",
];
/// Text only, so one question for the folder, not one for each new skill.
/// `.pi/commands` is the old name of `.pi/prompts`: a start without the latter renames it.
const WHOLE: [&str; 4] = [".pi/skills", ".pi/prompts", ".pi/themes", ".pi/commands"];
/// Also in the folders above.
const SKILLS: &str = ".agents/skills";

pub fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    let folder = place.folder;
    let mut all: BTreeSet<_> = found(folder, &EACH, &WHOLE)?.into_iter().collect();
    let home = fs::canonicalize(place.home).unwrap_or_else(|_| place.home.to_owned());
    let root = root_of(folder)?;
    for above in folder
        .ancestors()
        .take_while(|above| root.is_none_or(|root| above.starts_with(root)))
    {
        // The user's own skills, left out by the same rule as Pi's.
        if above != home {
            all.extend(found(above, &[], &[SKILLS])?);
        }
    }
    Ok(TrustFiles {
        unresolved: Vec::new(),
        ask_each_time: false,
        files: all.into_iter().collect(),
        asks: false,
        without: true,
        note: None,
    })
}

/// Where the search for skills ends. A repository seen through `/proc` does not end it: the tool
/// may not see one there.
fn root_of(folder: &Path) -> io::Result<Option<&Path>> {
    let Some(root) = repository_root(folder)? else {
        return Ok(None);
    };
    Ok((!through_proc(&root.join(".git/HEAD"))?).then_some(root))
}
