//! Which files of a folder OpenCode would run or take permissions from. It reads every level up
//! to `/`, asking nothing, so a file missed here is a program that runs unasked.

use super::command::start;
use super::home;
use crate::adapter::checkout::{Seen, repository_root, seen, through_proc};
use crate::adapter::found::Found;
use crate::adapter::{Place, TrustFiles};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Of `.opencode`: what is directly in them is run, or changes what an agent may do.
pub(super) const FOLDERS: [&str; 10] = [
    "plugin", "plugins", "command", "commands", "agent", "agents", "mode", "modes", "tool", "tools",
];
pub(super) const SETTINGS: [&str; 2] = ["opencode.json", "opencode.jsonc"];

pub(super) const COMMAND: &str = "프로필의 명령이 OpenCode의 설정을 바꿀 수 있어 이 폴더의 설정을 빼고 시작할 수 없습니다. OpenCode의 설정에서 허용한 것도 먼저 물을 수 있습니다.";
/// For a command that sets a variable of ours itself.
pub(super) const OWN_VARIABLE: &str = "프로필의 명령이 OpenCode의 설정을 바꿀 수 있어 이 폴더의 설정을 빼고 시작할 수 없습니다. 무엇을 먼저 물을지는 OpenCode의 설정이 정합니다.";
pub(super) const HOME: &str = "이 폴더의 설정을 빼면 홈 폴더의 OpenCode 설정이 막아 둔 것까지 풀릴 수 있어 빼고 시작할 수 없습니다.";

/// Why the folder's settings cannot be left out.
fn note(place: &Place<'_>) -> Option<&'static str> {
    let command = start(place.command);
    if command.overrides() {
        Some(OWN_VARIABLE)
    } else if !command.itself {
        Some(COMMAND)
    } else {
        home::dropped(place).lost.then_some(HOME)
    }
}

pub fn files(place: &Place<'_>) -> io::Result<TrustFiles> {
    let home = fs::canonicalize(place.home).unwrap_or_else(|_| place.home.to_owned());
    let mut found = Found::default();
    // The settings in the user's home are the user's own.
    for level in place.folder.ancestors().filter(|level| *level != home) {
        for name in SETTINGS {
            found.file(level.join(name))?;
        }
        let own = level.join(".opencode");
        directory(&mut found, &own)?;
    }
    let redirected =
        redirects(place, &mut found).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let note = redirected.then_some(MOVED).or_else(|| note(place));
    Ok(TrustFiles {
        unresolved: Vec::new(),
        ask_each_time: false,
        files: found.into_files(),
        asks: false,
        without: note.is_none(),
        note: note.map(str::to_owned),
    })
}

pub const MOVED: &str =
    "OpenCode가 이 폴더의 설정을 직접 읽도록 지정되어 있어 설정을 빼고 시작할 수 없습니다.";

fn directory(found: &mut Found, path: &Path) -> io::Result<()> {
    if found.enter(path)? {
        for name in SETTINGS.into_iter().chain(["package.json"]) {
            found.file(path.join(name))?;
        }
        for name in FOLDERS {
            found.entries(&path.join(name))?;
        }
    }
    Ok(())
}

/// Follow existing components, including links into a checkout from outside it.
/// Missing files may appear between turns. Dangling links and process-relative paths
/// cannot be resolved on behalf of the child.
fn resolved(path: &Path) -> io::Result<PathBuf> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    if !path.is_absolute() || path.to_str().is_none() || through_proc(path)? {
        return Err(invalid());
    }
    // Resolve the longest existing prefix. A missing suffix is still checked again
    // on each scan, so a new file or symlink there cannot escape a later question.
    for prefix in path.ancestors() {
        match seen(prefix)? {
            Seen::There => {
                let mut resolved = fs::canonicalize(prefix)?;
                for part in path
                    .strip_prefix(prefix)
                    .map_err(|_| invalid())?
                    .components()
                {
                    match part {
                        std::path::Component::ParentDir => {
                            resolved.pop();
                        }
                        std::path::Component::Normal(name) => resolved.push(name),
                        _ => return Err(invalid()),
                    }
                }
                return Ok(resolved);
            }
            Seen::Unsure => return Err(invalid()),
            Seen::Absent => {}
        }
    }
    Err(invalid())
}

/// Before a probe, relative locations are based on its own working folder.
pub fn check_locations(place: &Place<'_>) -> io::Result<()> {
    let (config, named) = super::own::locations(place);
    for path in [Some(config), named].into_iter().flatten() {
        resolved(&path)?;
    }
    Ok(())
}

fn redirects(place: &Place<'_>, found: &mut Found) -> io::Result<bool> {
    let (config, named) = super::own::locations(place);
    let config = (config != place.home.join(".config/opencode")).then_some(config);
    if config.is_none() && named.is_none() {
        return Ok(false);
    }
    let root = repository_root(place.folder)?.unwrap_or(place.folder);
    let mut redirected = false;
    for (path, dir) in [(config, true), (named, false)] {
        let Some(path) = path else { continue };
        let path = resolved(&path)?;
        if !path.starts_with(root) {
            continue;
        }
        redirected = true;
        if dir {
            directory(found, &path)?;
        } else {
            found.file(path)?;
        }
    }
    Ok(redirected)
}
