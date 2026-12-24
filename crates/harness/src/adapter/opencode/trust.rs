//! Which files of a folder OpenCode would run or take permissions from. It reads every level up
//! to `/`, asking nothing, so a file missed here is a program that runs unasked.

use super::{moves_settings, overrides};
use crate::adapter::found::Found;
use crate::adapter::{Place, TrustFiles};
use std::fs;
use std::io;

/// Of `.opencode`: what is directly in them is run, or changes what an agent may do.
pub(super) const FOLDERS: [&str; 10] = [
    "plugin", "plugins", "command", "commands", "agent", "agents", "mode", "modes", "tool", "tools",
];
pub(super) const SETTINGS: [&str; 2] = ["opencode.json", "opencode.jsonc"];

pub fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    let home = fs::canonicalize(place.home).unwrap_or_else(|_| place.home.to_owned());
    let mut found = Found::default();
    // The settings in the user's home are the user's own.
    for level in place.folder.ancestors().filter(|level| *level != home) {
        for name in SETTINGS {
            found.file(level.join(name))?;
        }
        let own = level.join(".opencode");
        if !found.enter(&own)? {
            continue;
        }
        for name in SETTINGS.into_iter().chain(["package.json"]) {
            found.file(own.join(name))?;
        }
        for name in FOLDERS {
            found.entries(&own.join(name))?;
        }
    }
    Ok(TrustFiles {
        files: found.into_files(),
        // Where the command moves the settings, what leaving them out drops cannot be known.
        without: !overrides(place.command) && !moves_settings(place.command),
    })
}
